export type Language = "fi" | "en";

export interface LocalizedText {
  fi: string;
  en: string;
}

export interface ClosurePeriod {
  kind: "seasonal" | "exceptional";
  startsOn: string;
  endsOn: string;
  reason?: Partial<LocalizedText>;
}

export interface GeoPoint {
  lat: number;
  lon: number;
}

export type Weekday = "Mon" | "Tue" | "Wed" | "Thu" | "Fri" | "Sat" | "Sun";

// A weekday on which the restaurant is regularly closed. It only explains a
// missing menu: the menu is still fetched, and a published menu wins.
export interface WeeklyClosure {
  weekday: Weekday;
  reason?: Partial<LocalizedText>;
}

export interface PublicRestaurant {
  id: string;
  order: number;
  name: LocalizedText;
  websiteUrl: string | null;
  /** Where the restaurant is, for sorting by distance. Optional: a new
   * restaurant can be listed before anyone has looked it up. */
  location?: GeoPoint;
  /** Walking metres to other restaurants by id, for sorting by distance
   * where paths are far from straight. A missing pair means unknown. */
  walkingMetres?: Record<string, number>;
  languages: Language[];
  closures: ClosurePeriod[];
}

export interface RestaurantCatalog {
  apiVersion: "v1";
  schemaVersion: 1;
  revision: string;
  restaurants: PublicRestaurant[];
}

export type SourceConfiguration =
  | { type: "compass"; costNumber: string }
  | { type: "compassRss"; costNumber: string }
  | { type: "huomen"; url: string }
  | { type: "antell"; slug: string }
  | { type: "pranzeria"; url: string };

export interface RestaurantConfiguration extends PublicRestaurant {
  source: SourceConfiguration;
  closedWeekdays?: WeeklyClosure[];
  offerOverrides?: OfferOverride[];
}

export interface ApiConfiguration {
  revision: string;
  cacheRevision: string;
  cacheFallbackRevisions?: string[];
  walkingDistances?: WalkingDistance[];
  restaurants: RestaurantConfiguration[];
}

/** Walking distance between two restaurants, either way round. */
export interface WalkingDistance {
  between: [string, string];
  metres: number;
}

export type ServiceStatus = "serving" | "closed" | "noMenu" | "unknown";
export type PriceAudience = "student" | "staff" | "guest";

export interface MenuPrice {
  amount: string;
  currency: "EUR";
  audiences?: PriceAudience[];
}

export interface GeneralOffer {
  id: string;
  label: string;
  price: MenuPrice;
  description?: string;
}

export interface OfferOverride {
  startsOn: string;
  endsOn?: string;
  offers: Array<{
    id: string;
    label: LocalizedText;
    amount: string;
    description?: Partial<LocalizedText>;
  }>;
}

export interface NutritionValue {
  name: string;
  amount: number;
  unit: string;
}

export interface RecipeDetails {
  id: string;
  name?: string;
  ingredients?: string;
  nutritionPer100g?: NutritionValue[];
  co2eKilogramsPer100Grams?: number;
  diets?: string[];
}

export interface LunchItem {
  id: string;
  name: string;
  description?: string;
  tags?: string[];
  notes?: string[];
  recipe?: RecipeDetails;
}

export interface MenuGroup {
  id: string;
  title?: string;
  prices: MenuPrice[];
  items: LunchItem[];
  sortOrder: number;
}

export interface ActiveClosure {
  kind: ClosurePeriod["kind"];
  startsOn: string;
  endsOn: string;
  reason?: string;
}

export interface MenuFreshness {
  fetchedAt: string;
  isStale: boolean;
}

export interface RestaurantMenu {
  apiVersion: "v1";
  schemaVersion: 1;
  restaurant: PublicRestaurant;
  requestedLanguage: Language;
  contentLanguage: Language;
  date: string;
  service: {
    status: ServiceStatus;
    hours?: string;
  };
  closure?: ActiveClosure;
  offers: GeneralOffer[];
  groups: MenuGroup[];
  freshness: MenuFreshness;
}

export interface LunchSnapshot {
  apiVersion: "v1";
  schemaVersion: 1;
  revision: string;
  requestedLanguage: Language;
  date: string;
  restaurants: PublicRestaurant[];
  menus: RestaurantMenu[];
}
