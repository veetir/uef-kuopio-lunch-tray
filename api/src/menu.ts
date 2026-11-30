import {
  cacheRevisions,
  publicRestaurant
} from "./catalog";
import type {
  ActiveClosure,
  Language,
  RestaurantConfiguration,
  RestaurantMenu
} from "./types";
import { fetchAntellMenu } from "./providers/antell";
import { fetchCompassMenu } from "./providers/compass";
import { fetchHuomenMenu } from "./providers/huomen";
import type {
  ParsedProviderMenu,
  ProviderAdapter
} from "./providers/provider";
import { fetchCompassRssMenu } from "./providers/rss";
import { fetchSorrentoMenu } from "./providers/sorrento";
import { validateMenu } from "./validate";

const providers: Record<RestaurantConfiguration["source"]["type"], ProviderAdapter> = {
  antell: fetchAntellMenu,
  compass: fetchCompassMenu,
  compassRss: fetchCompassRssMenu,
  huomen: fetchHuomenMenu,
  pranzeria: fetchSorrentoMenu
};

const providerFetchTimeoutMilliseconds = 15_000;

const timedProviderFetch: typeof fetch = async (input, init) => {
  const controller = new AbortController();
  const timeout = setTimeout(
    () => controller.abort("Upstream request timed out"),
    providerFetchTimeoutMilliseconds
  );
  try {
    return await fetch(input, {
      ...init,
      signal: controller.signal
    });
  } finally {
    clearTimeout(timeout);
  }
};

export async function fetchRestaurantMenu(
  restaurant: RestaurantConfiguration,
  language: Language,
  date: string,
  options: { fetcher?: typeof fetch; now?: Date } = {}
): Promise<RestaurantMenu> {
  const now = options.now ?? new Date();
  const activeClosure = closureForDate(restaurant, language, date);
  let parsed: ParsedProviderMenu;
  if (activeClosure) {
    parsed = {
      contentLanguage: restaurant.languages.includes(language)
        ? language
        : (restaurant.languages[0] ?? "fi"),
      status: "closed",
      offers: [],
      groups: []
    };
  } else {
    parsed = await providers[restaurant.source.type]({
      restaurant,
      language,
      date,
      fetcher: options.fetcher ?? timedProviderFetch
    });
    parsed.offers = configuredOffers(
      restaurant,
      parsed.offers,
      language,
      date
    );
  }
  const weeklyClosure =
    parsed.status === "serving"
      ? undefined
      : weeklyClosureForDate(restaurant, language, date);
  if (weeklyClosure) parsed.status = "closed";
  const explainedClosure = activeClosure ?? weeklyClosure;

  const publicValue = publicRestaurant(restaurant.id);
  if (!publicValue) throw new Error("Restaurant is missing from catalogue");
  const menu: RestaurantMenu = {
    apiVersion: "v1",
    schemaVersion: 1,
    restaurant: publicValue,
    requestedLanguage: language,
    contentLanguage: parsed.contentLanguage,
    date,
    service: {
      status: parsed.status,
      ...(parsed.hours ? { hours: parsed.hours } : {})
    },
    ...(explainedClosure ? { closure: explainedClosure } : {}),
    offers: parsed.offers,
    groups: parsed.groups,
    freshness: {
      fetchedAt: now.toISOString(),
      isStale: false
    }
  };
  validateMenu(menu);
  return menu;
}

export function configuredOffers(
  restaurant: RestaurantConfiguration,
  providerOffers: ParsedProviderMenu["offers"],
  language: Language,
  date: string
): ParsedProviderMenu["offers"] {
  const override = restaurant.offerOverrides?.find(
    candidate =>
      candidate.startsOn <= date &&
      (candidate.endsOn === undefined || candidate.endsOn >= date)
  );
  if (!override) return providerOffers;
  return override.offers.map(offer => ({
    id: offer.id,
    label: offer.label[language] || offer.label.fi || offer.label.en,
    price: {
      amount: offer.amount,
      currency: "EUR"
    },
    ...(offer.description?.[language] ||
    offer.description?.fi ||
    offer.description?.en
      ? {
          description:
            offer.description?.[language] ??
            offer.description?.fi ??
            offer.description?.en
        }
      : {})
  }));
}

export function unknownMenu(
  restaurant: RestaurantConfiguration,
  language: Language,
  date: string,
  _now = new Date()
): RestaurantMenu {
  const publicValue = publicRestaurant(restaurant.id);
  if (!publicValue) throw new Error("Restaurant is missing from catalogue");
  return {
    apiVersion: "v1",
    schemaVersion: 1,
    restaurant: publicValue,
    requestedLanguage: language,
    contentLanguage: restaurant.languages.includes(language)
      ? language
      : (restaurant.languages[0] ?? "fi"),
    date,
    service: { status: "unknown" },
    offers: [],
    groups: [],
    freshness: {
      fetchedAt: `${date}T00:00:00.000Z`,
      isStale: false
    }
  };
}

export function knownNonServingMenu(
  restaurant: RestaurantConfiguration,
  language: Language,
  date: string,
  _now = new Date()
): RestaurantMenu {
  const activeClosure = closureForDate(restaurant, language, date);
  const publicValue = publicRestaurant(restaurant.id);
  if (!publicValue) throw new Error("Restaurant is missing from catalogue");
  return {
    apiVersion: "v1",
    schemaVersion: 1,
    restaurant: publicValue,
    requestedLanguage: language,
    contentLanguage: restaurant.languages.includes(language)
      ? language
      : (restaurant.languages[0] ?? "fi"),
    date,
    service: { status: activeClosure ? "closed" : "noMenu" },
    ...(activeClosure ? { closure: activeClosure } : {}),
    offers: [],
    groups: [],
    freshness: {
      fetchedAt: `${date}T00:00:00.000Z`,
      isStale: false
    }
  };
}

export function staleMenu(menu: RestaurantMenu): RestaurantMenu {
  return {
    ...menu,
    freshness: {
      ...menu.freshness,
      isStale: true
    }
  };
}

export function closureForDate(
  restaurant: RestaurantConfiguration,
  language: Language,
  date: string
): ActiveClosure | undefined {
  const closure = restaurant.closures.find(
    candidate => candidate.startsOn <= date && candidate.endsOn >= date
  );
  if (!closure) return undefined;
  const reason =
    closure.reason?.[language] ??
    closure.reason?.fi ??
    closure.reason?.en;
  return {
    kind: closure.kind,
    startsOn: closure.startsOn,
    endsOn: closure.endsOn,
    ...(reason ? { reason } : {})
  };
}

const weekdayNames = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

function weekdayOf(date: string): string {
  return weekdayNames[new Date(`${date}T12:00:00Z`).getUTCDay()] ?? "";
}

function addDays(date: string, days: number): string {
  const next = new Date(`${date}T12:00:00Z`);
  next.setUTCDate(next.getUTCDate() + days);
  return next.toISOString().slice(0, 10);
}

// Weekends without lunch: Sundays everywhere, Saturdays everywhere except
// Snellmania.
export function isRegularNonServingDate(
  restaurant: RestaurantConfiguration,
  date: string
): boolean {
  const weekday = weekdayOf(date);
  return weekday === "Sun" ||
    (weekday === "Sat" && restaurant.id !== "snellmania");
}

function isClosedDate(
  restaurant: RestaurantConfiguration,
  date: string
): boolean {
  return isRegularNonServingDate(restaurant, date) ||
    restaurant.closedWeekdays?.some(
      closure => closure.weekday === weekdayOf(date)
    ) === true ||
    restaurant.closures.some(
      closure => closure.startsOn <= date && closure.endsOn >= date
    );
}

// A regular weekly closure, reported as an exceptional closure that ends on
// the last day of the closed stretch it starts (a Friday closure runs over
// the weekend). Clients show this as "closed until <endsOn>", where endsOn
// is the last closed day, so existing clients display it correctly.
export function weeklyClosureForDate(
  restaurant: RestaurantConfiguration,
  language: Language,
  date: string
): ActiveClosure | undefined {
  const closure = restaurant.closedWeekdays?.find(
    candidate => candidate.weekday === weekdayOf(date)
  );
  if (!closure) return undefined;
  let endsOn = date;
  // Bounded so a misconfigured restaurant that never opens cannot loop.
  for (let step = 0; step < 366; step += 1) {
    const next = addDays(endsOn, 1);
    if (!isClosedDate(restaurant, next)) break;
    endsOn = next;
  }
  const reason =
    closure.reason?.[language] ??
    closure.reason?.fi ??
    closure.reason?.en;
  return {
    kind: "exceptional",
    startsOn: date,
    endsOn,
    ...(reason ? { reason } : {})
  };
}

export function menuCacheKey(
  restaurantId: string,
  language: Language,
  date: string,
  cacheRevision = cacheRevisions()[0]
): string {
  return `v1:menu:${cacheRevision}:${restaurantId}:${date}:${language}`;
}

export function snapshotCacheKey(
  language: Language,
  date: string
): string {
  return `v1:snapshot:${cacheRevisions()[0]}:${date}:${language}`;
}

export function helsinkiDate(now = new Date()): string {
  return new Intl.DateTimeFormat("en-CA", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    timeZone: "Europe/Helsinki"
  }).format(now);
}
