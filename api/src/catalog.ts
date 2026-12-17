import rawConfiguration from "../config/restaurants.json";
import type {
  ApiConfiguration,
  WalkingDistance,
  PublicRestaurant,
  RestaurantCatalog,
  RestaurantConfiguration
} from "./types";

const isoDate = /^\d{4}-\d{2}-\d{2}$/;
const weekdays = new Set(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
const configuration = rawConfiguration as ApiConfiguration;
assertValidClosures(configuration.restaurants);
assertValidWeeklyClosures(configuration.restaurants);
assertValidWalkingDistances(
  configuration.restaurants,
  configuration.walkingDistances ?? []
);
const walkingMetres = walkingMetresByRestaurant(
  configuration.walkingDistances ?? []
);

export function assertValidWalkingDistances(
  restaurants: Array<Pick<RestaurantConfiguration, "id">>,
  distances: WalkingDistance[]
): void {
  const ids = new Set(restaurants.map(({ id }) => id));
  const seen = new Set<string>();
  for (const { between, metres } of distances) {
    const [from, to] = between;
    const key = [from, to].sort().join("|");
    if (
      !ids.has(from) ||
      !ids.has(to) ||
      from === to ||
      seen.has(key) ||
      !Number.isFinite(metres) ||
      metres < 0
    ) {
      throw new Error(`Invalid walking distance ${from}–${to}`);
    }
    seen.add(key);
  }
}

function walkingMetresByRestaurant(
  distances: WalkingDistance[]
): Map<string, Record<string, number>> {
  const result = new Map<string, Record<string, number>>();
  for (const { between: [from, to], metres } of distances) {
    result.set(from, { ...result.get(from), [to]: metres });
    result.set(to, { ...result.get(to), [from]: metres });
  }
  return result;
}

export function assertValidWeeklyClosures(
  restaurants: Array<Pick<RestaurantConfiguration, "id" | "closedWeekdays">>
): void {
  for (const restaurant of restaurants) {
    const seen = new Set<string>();
    for (const closure of restaurant.closedWeekdays ?? []) {
      if (!weekdays.has(closure.weekday) || seen.has(closure.weekday)) {
        throw new Error(`Invalid closed weekday for ${restaurant.id}`);
      }
      seen.add(closure.weekday);
    }
  }
}

export function assertValidClosures(
  restaurants: Array<Pick<RestaurantConfiguration, "id" | "closures">>
): void {
  for (const restaurant of restaurants) {
    const closures = [...restaurant.closures].sort((left, right) =>
      left.startsOn.localeCompare(right.startsOn)
    );
    for (const [index, closure] of closures.entries()) {
      if (
        !isoDate.test(closure.startsOn) ||
        !isoDate.test(closure.endsOn) ||
        closure.startsOn > closure.endsOn
      ) {
        throw new Error(`Invalid closure for ${restaurant.id}`);
      }
      const previous = closures[index - 1];
      if (previous && closure.startsOn <= previous.endsOn) {
        throw new Error(`Overlapping closures for ${restaurant.id}`);
      }
    }
  }
}

function toPublicRestaurant(
  restaurant: RestaurantConfiguration
): PublicRestaurant {
  const {
    id,
    order,
    name,
    websiteUrl,
    location,
    languages,
    closures
  } = restaurant;
  return {
    id,
    order,
    name,
    websiteUrl,
    ...(location ? { location } : {}),
    ...(walkingMetres.has(id) ? { walkingMetres: walkingMetres.get(id) } : {}),
    languages,
    closures
  };
}

export function restaurantConfigurations(): RestaurantConfiguration[] {
  return [...configuration.restaurants].sort(
    (left, right) => left.order - right.order
  );
}

export function restaurantCatalog(): RestaurantCatalog {
  return {
    apiVersion: "v1",
    schemaVersion: 1,
    revision: configuration.revision,
    restaurants: restaurantConfigurations().map(toPublicRestaurant)
  };
}

export function cacheRevisions(): string[] {
  return [
    configuration.cacheRevision,
    ...(configuration.cacheFallbackRevisions ?? [])
  ];
}

export function publicRestaurant(id: string): PublicRestaurant | undefined {
  const restaurant = configuration.restaurants.find(
    candidate => candidate.id === id
  );
  return restaurant ? toPublicRestaurant(restaurant) : undefined;
}

export function restaurantConfiguration(
  id: string
): RestaurantConfiguration | undefined {
  return configuration.restaurants.find(candidate => candidate.id === id);
}
