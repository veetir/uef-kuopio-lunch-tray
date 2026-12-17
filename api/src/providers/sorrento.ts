import {
  htmlText,
  itemFromText,
  normalizeText,
  stableResponseId
} from "../normalize";
import type { Language, LunchItem } from "../types";
import { parseDateNear } from "./dates";
import {
  extractGeneralOffers,
  type OfferDefinition
} from "./offers";
import {
  fetchOrDefault,
  responseText,
  type ParsedProviderMenu,
  type ProviderRequest
} from "./provider";

const weekdays =
  "maanantai|tiistai|keskiviikko|torstai|perjantai|lauantai|sunnuntai|" +
  "monday|tuesday|wednesday|thursday|friday|saturday|sunday";
const datePattern =
  "(?:\\d{4}[-/]\\d{1,2}[-/]\\d{1,2}|\\d{1,2}[./-]\\d{1,2}(?:[./-]\\d{2,4})?\\.?)";

const sorrentoOffers: OfferDefinition[] = [
  {
    id: "salad-lunch",
    labels: { fi: "Salaattilounas", en: "Salad lunch" },
    patterns: ["Salaattilounas"]
  },
  {
    id: "lunch-buffet",
    labels: { fi: "Lounasbuffet", en: "Lunch buffet" },
    patterns: ["Lounasbuffet"]
  },
  {
    id: "contract-lunch",
    labels: { fi: "Sopimuslounas", en: "Contract lunch" },
    patterns: ["Sopimuslounas"]
  }
];

export async function fetchSorrentoMenu(
  request: ProviderRequest
): Promise<ParsedProviderMenu> {
  if (request.restaurant.source.type !== "pranzeria") {
    throw new Error("Invalid Sorrento configuration");
  }
  const language = request.restaurant.languages.includes(request.language)
    ? request.language
    : (request.restaurant.languages[0] ?? "fi");
  const html = await responseText(
    await fetchOrDefault(request.fetcher)(request.restaurant.source.url, {
      headers: { Accept: "text/html" }
    })
  );
  return parseSorrento(html, language, request.date);
}

export function parseSorrento(
  html: string,
  contentLanguage: Language,
  date: string
): ParsedProviderMenu {
  const hours = extractSorrentoHours(html);
  const linesByDate = new Map<string, string[]>();
  let activeDate: string | undefined;
  const blockExpression =
    /<\/(?:section|article|main)>|<(p|h[1-6]|li)\b[^>]*>([\s\S]*?)<\/\1>/gi;

  for (const block of html.matchAll(blockExpression)) {
    // The final day may have no diet legend. Do not let it consume the
    // next page section (meeting packages, contact details, or the footer).
    if (!block[1]) {
      activeDate = undefined;
      continue;
    }
    const lines = (block[2] ?? "")
      .split(/<br\s*\/?>/gi)
      .map(htmlText)
      .filter(Boolean);
    for (const line of lines) {
      if (containsOffer(line)) continue;
      const header = parseDayHeader(line, date);
      if (header) {
        activeDate = header.date;
        if (!linesByDate.has(header.date)) linesByDate.set(header.date, []);
        if (header.trailing) linesByDate.get(header.date)?.push(header.trailing);
        continue;
      }
      if (/^h[1-6]$/i.test(block[1]) || isLegend(line)) {
        activeDate = undefined;
        continue;
      }
      if (activeDate) linesByDate.get(activeDate)?.push(line);
    }
  }

  const rawLines = normalizeSorrentoLines(linesByDate.get(date) ?? []);
  const items = rawLines
    .map((line, index) =>
      itemFromText(line, stableResponseId("item", index))
    )
    .filter((candidate): candidate is LunchItem => candidate !== undefined);
  const offers = extractGeneralOffers(
    html,
    contentLanguage,
    sorrentoOffers
  ).map(offer => ({
    ...offer,
    ...(offer.description
      ? {
          description: sentenceCaseAllCaps(
            offer.description,
            contentLanguage
          )
        }
      : {})
  }));

  return {
    contentLanguage,
    status: linesByDate.has(date)
      ? items.length
        ? "serving"
        : "noMenu"
      : "noMenu",
    ...(hours ? { hours } : {}),
    offers,
    groups: items.map((item, index) => ({
      id: stableResponseId("group", index),
      prices: [],
      items: splitTranslation(item),
      sortOrder: index
    }))
  };
}

const dietToken = String.raw`(?:[A-ZÅÄÖ]{1,4}|Veg|VS|ILM)`;
const dietsOnly = new RegExp(`^${dietToken}(?:\\s*,\\s*${dietToken})*$`);

/**
 * Sorrento writes most dishes as "Salmone alla Mediterranea (Uunilohta
 * Välimeren tapaan)". The Finnish explanation becomes the group's second
 * item, which every client already draws as a grey side line under the dish,
 * as with Snellmania's sides. Diet tags stay on the dish.
 */
function splitTranslation(item: LunchItem): LunchItem[] {
  const match = item.name.match(/^(.*\S)\s*\(([^()]+)\)$/);
  const dish = match?.[1]?.trim();
  const explanation = match?.[2]?.trim();
  if (!dish || !explanation || dietsOnly.test(explanation)) return [item];
  return [
    { ...item, name: dish },
    { id: `${item.id}-fi`, name: explanation }
  ];
}

function sentenceCaseAllCaps(value: string, language: Language): string {
  const letters = Array.from(value).filter(
    character =>
      character.toLocaleLowerCase(language) !==
      character.toLocaleUpperCase(language)
  );
  if (
    !letters.length ||
    letters.some(
      character => character !== character.toLocaleUpperCase(language)
    )
  ) {
    return value;
  }

  const lower = value.toLocaleLowerCase(language);
  return lower.replace(/\p{L}/u, character =>
    character.toLocaleUpperCase(language)
  );
}

function extractSorrentoHours(html: string): string | undefined {
  const match = htmlText(html).match(
    /\bma\s*[-–—]\s*pe(?:\s+klo)?\s*(\d{1,2})[.:](\d{2})\s*[-–—]\s*(\d{1,2})[.:](\d{2})\b/i
  );
  if (!match) return undefined;

  const startHour = Number(match[1]);
  const startMinute = Number(match[2]);
  const endHour = Number(match[3]);
  const endMinute = Number(match[4]);
  if (
    startHour > 23 ||
    endHour > 23 ||
    startMinute > 59 ||
    endMinute > 59 ||
    startHour * 60 + startMinute >= endHour * 60 + endMinute
  ) {
    return undefined;
  }

  const time = (hour: number, minute: number) =>
    `${String(hour).padStart(2, "0")}:${String(minute).padStart(2, "0")}`;
  return `${time(startHour, startMinute)}–${time(endHour, endMinute)}`;
}

function parseDayHeader(
  value: string,
  referenceIso: string
): { date: string; trailing: string } | undefined {
  const clean = normalizeText(value);
  const expressions = [
    new RegExp(`^(?:${weekdays})\\s+(${datePattern})(.*)$`, "i"),
    new RegExp(`^(${datePattern})(.*)$`, "i")
  ];
  for (const expression of expressions) {
    const match = clean.match(expression);
    if (!match?.[1]) continue;
    const rest = normalizeText(match[2]).replace(/^[\s:,\-–|/]+|[\s:,\-–|/]+$/g, "");
    if (
      !match[1].includes("/") &&
      (match[1].match(/\./g)?.length ?? 0) <= 1 &&
      /^-\s*\d{1,2}[.:]\d{2}/.test(normalizeText(match[2]))
    ) {
      continue;
    }
    const parsed = parseDateNear(
      match[1],
      referenceIso,
      match[1].match(/\d{4}/) ? undefined : 14
    );
    if (parsed) return { date: parsed, trailing: rest };
  }
  return undefined;
}

function containsOffer(value: string): boolean {
  return /\b(?:SALAATTILOUNAS|LOUNASBUFFET|SOPIMUSLOUNAS)\b[^0-9]{0,30}\d{1,3}[,.]\d{1,3}\s*(?:€|EUR)/i.test(
    value
  );
}

function isLegend(value: string): boolean {
  return (
    /^(?:L|G|M|V|VG)\s*=/.test(value) ||
    ["Laktoositon", "Gluteeniton", "Maidoton", "Kasvis", "Vegaani"].some(
      token => value.includes(token)
    )
  );
}

// Sorrento adds notes to the menu now and then, in capitals and usually
// starred: "... V, Myös G *PASTA LIVE", or "*PASTA LIVE" on a line of its
// own. A starred note runs to the end of the line and has no lowercase
// letters; a star followed by ordinary text ("Stir Fry*perinteinen ...")
// belongs to the dish and stays.
const trailingNote = /\s*\*+[^*\p{Ll}]*$/u;

/** A line that is only a note: capitals with a real word, no dish text. */
function isNote(value: string): boolean {
  return !/\p{Ll}/u.test(value) && /\p{Lu}{3,}/u.test(value);
}

const sorrentoTag = String.raw`(?:L|G|M|V|VG|VE|Veg|VS|ILM|A|\*)`;
const onlyDietTags = new RegExp(
  `^${sorrentoTag}(?:\\s*[,;]?\\s*${sorrentoTag})*$`
);

function normalizeSorrentoLines(values: string[]): string[] {
  const result: string[] = [];
  for (const raw of values) {
    const clean = normalizeText(normalizeText(raw).replace(trailingNote, ""))
      .replace(/pyydet(?:t|)äessä\s+G/gi, "G")
      .replace(/\bmyös\s+G\b/gi, "G");
    if (!clean || isNote(clean)) continue;
    // "Pollo alla Sarda (…)" with its "G, L" in a paragraph of its own:
    // the tags belong to the dish above, not to a dish called "G".
    if (onlyDietTags.test(clean) && result.length) {
      result[result.length - 1] = `${result[result.length - 1]} ${clean}`;
      continue;
    }
    for (const line of splitFusedItems(clean).map(closeParenthesis)) {
      if (line && result[result.length - 1] !== line) result.push(line);
    }
  }
  return result;
}

/**
 * "Pollo al curry (Paistettua kananleikettä currykastikkeella G, L": the
 * description's closing parenthesis goes missing now and then. Put it back
 * before the diet tags.
 */
function closeParenthesis(value: string): string {
  const opened = value.split("(").length - value.split(")").length;
  if (opened !== 1 || !/\([^)]*$/.test(value)) return value;
  const tags = value.match(/(?:[\s,]+(?:L|G|M|V|VG))+$/);
  const end = tags?.index ?? value.length;
  return `${value.slice(0, end).trimEnd()})${value.slice(end)}`;
}

function splitFusedItems(value: string): string[] {
  const starts =
    /\b(?:Pasta|Pollo|Manzo|Maiale|Salmone|Gnocchi|Cotoletta|Porco|Spezzatino|Lasagne|Risotto|Ravioli|Tagliatelle|Spaghetti|Fusilli|Penne|Rigatoni)\b/g;
  const matches = [...value.matchAll(starts)];
  if (matches.length < 2) return value ? [value] : [];
  const result: string[] = [];
  let start = 0;
  for (const match of matches.slice(1)) {
    const index = match.index ?? 0;
    const before = value.slice(start, index).trimEnd();
    if (/(?:\b(?:G|L|M|V|VG)\b|pyydettäessä\s+G)$/i.test(before)) {
      result.push(normalizeText(before));
      start = index;
    }
  }
  result.push(normalizeText(value.slice(start)));
  return result.filter(Boolean);
}
