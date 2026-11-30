import { describe, expect, it, vi } from "vitest";
import {
  assertValidWeeklyClosures,
  restaurantConfiguration
} from "../src/catalog";
import { handleRequest, scheduledRestaurants } from "../src/index";
import { fetchRestaurantMenu, weeklyClosureForDate } from "../src/menu";
import { validateMenu } from "../src/validate";

const mediteknia = restaurantConfiguration("mediteknia")!;
const friday = "2026-11-20";
const thursday = "2026-11-19";

function compassFetcher(date: string, dishes: string[]) {
  return vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input));
    if (url.pathname === "/menuapi/feed/json") {
      return Response.json({
        MenusForDays: dishes.length
          ? [{ Date: date, SetMenus: [{ Components: dishes.map(d => `${d} (L)`) }] }]
          : []
      });
    }
    // Recipe enrichment is optional and not under test here.
    return new Response("Unavailable", { status: 503 });
  });
}

describe("weekly closures", () => {
  it("explains a missing Friday menu at Mediteknia as a closure", async () => {
    const menu = await fetchRestaurantMenu(mediteknia, "en", friday, {
      fetcher: compassFetcher(friday, [])
    });

    expect(menu.service.status).toBe("closed");
    expect(menu.closure).toEqual({
      kind: "exceptional",
      startsOn: friday,
      // Runs over the weekend so clients say "closed until Sunday 22 Nov".
      endsOn: "2026-11-22",
      reason: "Open Mon–Thu"
    });
    expect(() => validateMenu(menu)).not.toThrow();
  });

  it("still fetches on Fridays and serves a menu that was published", async () => {
    const fetcher = compassFetcher(friday, ["Lohikeittoa"]);
    const menu = await fetchRestaurantMenu(mediteknia, "fi", friday, { fetcher });

    expect(fetcher).toHaveBeenCalled();
    expect(menu.service.status).toBe("serving");
    expect(menu.closure).toBeUndefined();
  });

  it("leaves other weekdays as a plain missing menu", async () => {
    const menu = await fetchRestaurantMenu(mediteknia, "fi", thursday, {
      fetcher: compassFetcher(thursday, [])
    });

    expect(menu.service.status).toBe("noMenu");
    expect(menu.closure).toBeUndefined();
  });

  it("uses the localized reason", () => {
    expect(weeklyClosureForDate(mediteknia, "fi", friday)?.reason)
      .toBe("Avoinna ma–to");
    expect(weeklyClosureForDate(mediteknia, "en", thursday)).toBeUndefined();
  });

  it("reports a Friday cache miss as unknown because no menu was read", async () => {
    // The API only answers for today, so pin the clock to that Friday.
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-11-20T09:00:00.000Z"));
    const response = await handleRequest(
      new Request(
        `https://lunch.example/v1/restaurants/mediteknia/menu?language=en&date=${friday}`
      )
    ).finally(() => vi.useRealTimers());
    const body = await response.json() as { service: { status: string }; closure?: { reason?: string } };

    expect(body.service.status).toBe("unknown");
    expect(body.closure).toBeUndefined();
  });

  it("keeps Mediteknia in the scheduled refresh on Fridays", () => {
    // Friday 2026-11-20 from 00:00 to 15:00 Helsinki time (UTC+2).
    const start = Date.parse("2026-11-19T22:00:00.000Z");
    const refreshed = new Set<string>();
    for (let slot = 0; slot < 15 * 10; slot += 1) {
      for (const restaurant of scheduledRestaurants(new Date(start + slot * 6 * 60 * 1000))) {
        refreshed.add(restaurant.id);
      }
    }

    expect(refreshed).toContain("mediteknia");
  });

  it("extends a weekly closure through a following dated closure", () => {
    const restaurant = {
      ...mediteknia,
      closures: [
        { kind: "seasonal" as const, startsOn: "2026-11-23", endsOn: "2026-11-25" }
      ]
    };

    expect(weeklyClosureForDate(restaurant, "en", friday)?.endsOn)
      .toBe("2026-11-25");
  });

  it("does not extend over a Saturday at Snellmania-style restaurants", () => {
    const restaurant = {
      ...mediteknia,
      id: "snellmania",
      closures: []
    };

    expect(weeklyClosureForDate(restaurant, "en", friday)?.endsOn)
      .toBe(friday);
  });

  it("rejects unknown or repeated weekdays in config", () => {
    expect(() => assertValidWeeklyClosures([
      { id: "x", closedWeekdays: [{ weekday: "Fri" }, { weekday: "Fri" }] }
    ])).toThrow();
    expect(() => assertValidWeeklyClosures([
      { id: "x", closedWeekdays: [{ weekday: "Friday" as "Fri" }] }
    ])).toThrow();
  });
});
