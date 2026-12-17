import { describe, expect, it, vi } from "vitest";
import contractMenu from "./fixtures/contract-menu.json";
import huomenFixture from "./fixtures/huomen.json";
import antellRound from "./fixtures/antell-round-friday-snippet.html?raw";
import antellHours from "./fixtures/antell-hours-snippet.html?raw";
import huomenHours from "./fixtures/huomen-hours-snippet.html?raw";
import pranzeriaWeek42 from "./fixtures/pranzeria-week42.html?raw";
import pranzeria from "./fixtures/pranzeria-snippet.html?raw";
import snellari from "./fixtures/snellari.rss?raw";
import snellariNamedEntity from "./fixtures/snellari-named-entity.rss?raw";
import snellariPage from "./fixtures/snellari-page-snippet.html?raw";
import { restaurantConfiguration } from "../src/catalog";
import { fetchRestaurantMenu } from "../src/menu";
import { parseAntell } from "../src/providers/antell";
import {
  parseCompassGroups,
  parseCompassRecipe
} from "../src/providers/compass";
import { parseHuomen } from "../src/providers/huomen";
import { decodeHtml, htmlText } from "../src/normalize";
import { parseCompassRss } from "../src/providers/rss";
import { parseSorrento } from "../src/providers/sorrento";
import {
  fetchOrDefault,
  responseText
} from "../src/providers/provider";
import { validateMenu } from "../src/validate";
import type { RestaurantMenu } from "../src/types";

describe("v1 menu contract", () => {
  it("accepts offers, audience prices, recipes and price-free groups", () => {
    expect(() => validateMenu(contractMenu as RestaurantMenu)).not.toThrow();
    const menu = contractMenu as RestaurantMenu;
    expect(menu.groups[1]?.items).toHaveLength(1);
    expect(menu.groups[2]).not.toHaveProperty("title");
    expect(menu.groups[2]?.prices).toEqual([]);
  });
});

describe("provider normalization", () => {
  it("decodes named HTML entities beyond the Finnish letters", () => {
    // The Compass RSS feed escapes HTML twice, so the raw feed contains
    // "Gold&amp;amp;Green&amp;reg;" and only the second pass yields "®".
    expect(
      htmlText(
        decodeHtml("&lt;p&gt;Gold&amp;amp;Green&amp;reg;-suikaleita&lt;/p&gt;")
      )
    ).toBe("Gold&Green®-suikaleita");
    expect(decodeHtml("Cr&egrave;me br&ucirc;l&eacute;e &ndash; 3&euro; &trade;"))
      .toBe("Crème brûlée – 3€ ™");
    expect(decodeHtml("&Auml;&aring;&Ouml;&nbsp;&unknownentity;"))
      .toBe("ÄåÖ\u00a0&unknownentity;");
  });

  it("identifies every upstream request", async () => {
    const baseFetch = vi.fn(async (
      _input: RequestInfo | URL,
      _init?: RequestInit
    ) => new Response("ok"));
    const identifiedFetch = fetchOrDefault(
      baseFetch as unknown as typeof fetch
    );

    await identifiedFetch("https://example.com", {
      headers: { Accept: "application/json" }
    });

    const init = baseFetch.mock.calls[0]?.[1] as RequestInit | undefined;
    const headers = new Headers(init?.headers);
    expect(headers.get("User-Agent")).toBe(
      "UEFKuopioLunchAPI/1.0 (+https://lunch.veeti.dev)"
    );
    expect(headers.get("Accept")).toBe("application/json");
    expect(init?.signal).toBeInstanceOf(AbortSignal);
  });

  it("rejects oversized upstream responses before parsing", async () => {
    await expect(
      responseText(new Response("small", {
        headers: { "Content-Length": "2097153" }
      }))
    ).rejects.toThrow("size limit");
    await expect(
      responseText(new Response("x".repeat(2 * 1024 * 1024 + 1)))
    ).rejects.toThrow("size limit");
  });

  it("preserves Compass titleless items and maps Tietoteknia prices", () => {
    const groups = parseCompassGroups(
      [
        {
          SortOrder: 1,
          Name: "LOUNAS BUFFA",
          Price: "13,30€ / opisk.3.100EUR",
          Components: ["Härkäpapua tikka masala (G, L, M, Veg)"]
        },
        {
          SortOrder: 2,
          Name: "JÄLKKÄRI",
          Price: "Opisk. 1,80€",
          Components: ["Omena-kauramurupaistos"]
        },
        {
          SortOrder: 3,
          Name: null,
          Price: null,
          Components: ["Satokauden kasviksia"]
        },
        {
          SortOrder: 4,
          Name: "Menu",
          Price: null,
          Components: []
        }
      ],
      "tietoteknia"
    );

    expect(groups).toHaveLength(3);
    expect(groups[0]?.prices).toEqual([
      {
        amount: "13.30",
        currency: "EUR",
        audiences: ["staff", "guest"]
      },
      {
        amount: "3.10",
        currency: "EUR",
        audiences: ["student"]
      }
    ]);
    expect(groups[1]?.prices[0]?.audiences).toEqual([
      "student",
      "staff",
      "guest"
    ]);
    expect(groups[2]).not.toHaveProperty("title");
    expect(groups[2]?.items[0]?.name).toBe("Satokauden kasviksia");
  });

  it("does not turn a missing Compass CO2 value into zero", () => {
    expect(
      parseCompassRecipe(
        { recipeId: 42, kgCO2ePer100g: null },
        42
      )
    ).toBeUndefined();
    expect(
      parseCompassRecipe(
        { recipeId: 42, kgCO2ePer100g: 0 },
        42
      )
    ).toMatchObject({ co2eKilogramsPer100Grams: 0 });
  });

  it("parses Compass RSS items and their diet suffixes", () => {
    const parsed = parseCompassRss(snellari, "fi", "2026-02-23");
    expect(parsed.status).toBe("serving");
    expect(parsed.groups[0]?.items[0]).toMatchObject({
      name: "Juustoista peruna-pinaattisosekeittoa",
      tags: ["*", "A", "G", "ILM", "L"]
    });
  });

  it("decodes named HTML entities in a Compass RSS API menu", async () => {
    const restaurant = restaurantConfiguration("cafe-snellari");
    expect(restaurant).toBeDefined();
    const menu = await fetchRestaurantMenu(
      restaurant!,
      "fi",
      "2026-09-03",
      {
        fetcher: vi.fn(async input =>
          new Response(
            String(input).includes("/menuapi/")
              ? snellariNamedEntity
              : snellariPage
          )
        ),
        now: new Date("2026-09-03T08:00:00.000Z")
      }
    );
    expect(menu.service).toEqual({
      status: "serving",
      hours: "10:30–13:00"
    });
    expect(menu.groups[0]?.items.at(-1)).toMatchObject({
      name: "Vönerlastuja",
      tags: ["A", "ILM", "L", "M", "Veg"]
    });
  });

  it("parses Huomen items and infers general offers from its JSON", () => {
    const parsed = parseHuomen(
      JSON.stringify(huomenFixture),
      huomenHours,
      "fi",
      "2026-02-23"
    );
    expect(parsed.status).toBe("serving");
    expect(parsed.hours).toBe("10:30–13:00");
    expect(parsed.offers).toEqual([
      {
        id: "soup-lunch",
        label: "Keittolounas",
        price: { amount: "10.90", currency: "EUR" }
      },
      {
        id: "lunch",
        label: "Lounas",
        price: { amount: "12.90", currency: "EUR" }
      }
    ]);
    expect(parsed.groups[0]?.prices).toEqual([]);
  });

  it("parses Antell group prices into staff/guest and student audiences", () => {
    const parsed = parseAntell(
      antellRound,
      antellHours,
      "fi",
      "2026-02-20",
      "friday"
    );
    expect(parsed.status).toBe("serving");
    expect(parsed.hours).toBe("10:30–13:00");
    expect(parsed.groups[0]?.prices).toEqual([
      {
        amount: "12.50",
        currency: "EUR",
        audiences: ["staff", "guest"]
      },
      {
        amount: "3.10",
        currency: "EUR",
        audiences: ["student"]
      }
    ]);
  });

  it("parses Highway lunch hours independently of restaurant hours", () => {
    const detailHtml = antellHours.replace(
      "10.30 &#8211; 13.00",
      "10.30 &#8211; 12.30"
    );
    const parsed = parseAntell(
      antellRound,
      detailHtml,
      "fi",
      "2026-02-20",
      "friday"
    );
    expect(parsed.hours).toBe("10:30–12:30");
  });

  it("does not mistake later café hours for missing Antell lunch hours", () => {
    const parsed = parseAntell(
      antellRound,
      `<h3 class="title">Lounas</h3><p>Ei ilmoitettu</p>
       <h3 class="title">Kahvila</h3><span class="hours">8.00–14.00</span>`,
      "fi",
      "2026-02-20",
      "friday"
    );
    expect(parsed.hours).toBeUndefined();
  });

  it("matches Antell recipe details across hyphen variants", () => {
    const parsed = parseAntell(
      `<div class="menu-date">Tiistai 22.9</div>
       <section class="menu-section">
         <h2 class="menu-title">Pääruoaksi</h2>
         <ul><li>Butter chicken - kanaa intialaisittain (A, G, L)</li></ul>
       </section>`,
      `<section id="panel-Tuesday">
         <li>
           <button class="accordion__button">
             Butter chicken &#8211; kanaa intialaisittain
           </button>
           <div class="tooltip__body">Broileri, tomaatti, kerma</div>
         </li>
       </section>`,
      "fi",
      "2026-09-22",
      "tuesday"
    );

    expect(parsed.groups[0]?.items[0]?.recipe?.ingredients).toBe(
      "Broileri, tomaatti, kerma"
    );
  });

  it("parses Sorrento dishes with standalone diet tags", () => {
    const parsed = parseSorrento(
      `<h6><strong>20SALAATTILOUNAS 10.90 € (SIS. SALAATTI, KAHVI)</strong></h6>
       <h6><strong>LOUNASBUFFET 14.00 € (SIS. PIZZA, PASTA)</strong></h6>
       <h6><strong>SOPIMUSLOUNAS 13.80 €</strong></h6>${pranzeria}`,
      "fi",
      "2026-03-20"
    );
    expect(parsed.status).toBe("serving");
    expect(parsed.hours).toBe("10:30–14:00");
    expect(parsed.offers).toHaveLength(3);
    expect(parsed.offers[0]).toMatchObject({
      id: "salad-lunch",
      description: "Salaatti, kahvi"
    });
    const dishes = parsed.groups.map(group => group.items[0]);
    expect(
      dishes.find(item => item?.name.startsWith("Spezzatino Di Manzo"))?.tags
    ).toEqual(["G", "L"]);
    expect(
      dishes.find(item => item?.name.startsWith("Gnocchi Burro"))?.tags
    ).toEqual(["V", "G"]);
  });

  it("stops the final Sorrento day at the menu section without a diet legend", () => {
    const parsed = parseSorrento(pranzeriaWeek42, "fi", "2026-10-16");
    expect(parsed.status).toBe("serving");
    expect(parsed.hours).toBe("10:30–14:00");
    expect(
      parsed.groups.map(group => group.items.map(item => item.name))
    ).toEqual([
      ["Salaatti & AntipastoBuffet"],
      ["Manzo Stir Fry", "Naudan Paistia Stir Fry*perinteinen kiinalainen paistotekniikka"],
      ["Pasta Alla Calabrese", "Pastaa Tomaatti-Ndujakastikkeessa"],
      ["Roomalainen FocacciaPizzaBuffet"],
      ["RosmariiniPerunoita"]
    ]);
  });

  it.each(["L, Myös G", "L , Myös G", "L, myös G", "L, MYÖS G", "L, Myös\u00a0G"])(
    "parses Sorrento's %s suffix as diet tags",
    suffix => {
      const parsed = parseSorrento(
        `<p>Perjantai 16.10.2026</p><p>Pasta Alla Calabrese ${suffix}</p>`,
        "fi", "2026-10-16"
      );
      expect(parsed.groups[0]?.items[0]).toMatchObject({
        name: "Pasta Alla Calabrese",
        tags: ["L", "G"]
      });
    }
  );

  it("cleans up Sorrento's notes and a missing closing parenthesis", () => {
    const html =
      `<p>Maanantai 23.11.2026</p><p>Salaatti &amp; antipastobuffet</p>` +
      `<p>Ravioli al gorgonzola (Tuoretta raviolipastaa gorgonzolakastikkeella) V,` +
      `<span class="Apple-converted-space">  </span>Myös G ` +
      `<span class="Apple-converted-space">    </span><b>*PASTA LIVE` +
      `<span class="Apple-converted-space"> </span></b><b></b></p>` +
      `<p>Roomalainen pinsabuffet</p>` +
      `<p>Perjantai 27.11.2026</p>` +
      `<p>Pasta alla crema di salmone (Pastaa savulohicremella) L , Myös G</p>` +
      `<p><b>*PASTA LIVE<span class="Apple-converted-space"> </span></b> ` +
      `<span class="Apple-converted-space"> </span></p>` +
      `<p>UUTUUS!</p><p>Roomalainen pinsabuffet</p>` +
      `<p>Torstai 26.11.2026</p>` +
      `<p>Pollo al curry (Paistettua kananleikettä currykastikkeella G, L</p>`;

    expect(
      parseSorrento(html, "fi", "2026-11-23").groups.map(group => group.items)
    ).toEqual([
      [{ id: "item-1", name: "Salaatti & antipastobuffet" }],
      [
        { id: "item-2", name: "Ravioli al gorgonzola", tags: ["V", "G"] },
        { id: "item-2-fi", name: "Tuoretta raviolipastaa gorgonzolakastikkeella" }
      ],
      [{ id: "item-3", name: "Roomalainen pinsabuffet" }]
    ]);
    expect(
      parseSorrento(html, "fi", "2026-11-27").groups.map(group => group.items.map(item => item.name))
    ).toEqual([
      ["Pasta alla crema di salmone", "Pastaa savulohicremella"],
      ["Roomalainen pinsabuffet"]
    ]);
    expect(parseSorrento(html, "fi", "2026-11-26").groups[0]?.items).toEqual([
      { id: "item-1", name: "Pollo al curry", tags: ["G", "L"] },
      { id: "item-1-fi", name: "Paistettua kananleikettä currykastikkeella" }
    ]);
  });

  it.each([12, 13, 14, 15, 16])("preserves all five dishes for October %s", day => {
    const parsed = parseSorrento(pranzeriaWeek42, "fi", `2026-10-${day}`);
    expect(parsed.groups).toHaveLength(5);
    expect(parsed.groups.map(group => group.sortOrder)).toEqual([0, 1, 2, 3, 4]);
  });

  it("gives Sorrento's diet tags in their own paragraph to the dish above", () => {
    const parsed = parseSorrento(
      `<p>Tiistai 15.12.2026</p>` +
        `<p>Pollo alla Sarda (Paistettua kananleikettä kermaisessa juusto-perunakastikkeessa)</p>` +
        `<p><span class="Apple-converted-space">\u00a0</span>G,<span class="Apple-converted-space">\u00a0 </span>L</p>` +
        `<p>Roomalainen focacciapizzabuffet</p>`,
      "fi",
      "2026-12-15"
    );
    expect(parsed.groups.map(group => group.items)).toEqual([
      [
        { id: "item-1", name: "Pollo alla Sarda", tags: ["G", "L"] },
        { id: "item-1-fi", name: "Paistettua kananleikettä kermaisessa juusto-perunakastikkeessa" }
      ],
      [{ id: "item-2", name: "Roomalainen focacciapizzabuffet" }]
    ]);
  });

  it("keeps a Sorrento dish whole when its brackets only hold diet codes", () => {
    const parsed = parseSorrento(
      `<p>Keskiviikko 9.12.2026</p><p>Risotto alla Milanese (G, L)</p>` +
        `<p>Ali di pollo alla Calabra (Kanansiipiä ndujakastikkeella) L</p>`,
      "fi",
      "2026-12-09"
    );
    expect(parsed.groups.map(group => group.items.map(item => item.name))).toEqual([
      [parsed.groups[0]?.items[0]?.name],
      ["Ali di pollo alla Calabra", "Kanansiipiä ndujakastikkeella"]
    ]);
    expect(parsed.groups[0]?.items[0]?.name).toMatch(/^Risotto alla Milanese/);
    expect(parsed.groups[1]?.items[0]?.tags).toEqual(["L"]);
  });

  it("stops at unrelated headings even inside the same section", () => {
    const parsed = parseSorrento(
      `<section><h3>Perjantai 16.10.2026</h3><p>Risotto</p>
       <h2>Tilaisuudet</h2><p>Kahvitarjoilu</p></section>`,
      "fi", "2026-10-16"
    );
    expect(parsed.groups[0]?.items.map(item => item.name)).toEqual(["Risotto"]);
  });

  it("stops at section boundaries even without a following heading", () => {
    const parsed = parseSorrento(
      `<section><p>Perjantai 16.10.2026</p><p>Risotto</p></section>
       <section><p>Kahvitarjoilu</p></section><footer><p>Sitemap</p></footer>`,
      "fi", "2026-10-16"
    );
    expect(parsed.groups[0]?.items.map(item => item.name)).toEqual(["Risotto"]);
    expect(parseSorrento(pranzeriaWeek42, "fi", "2026-10-17").groups).toEqual([]);
  });

  it("preserves mixed-case Sorrento offer descriptions", () => {
    const parsed = parseSorrento(
      `<h6><strong>SALAATTILOUNAS 10.90 € (SIS. Salaatti, focaccia)</strong></h6>`,
      "fi",
      "2026-03-20"
    );

    expect(parsed.offers[0]?.description).toBe("Salaatti, focaccia");
  });
});
