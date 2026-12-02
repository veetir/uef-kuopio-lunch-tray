//! The restaurant catalogue: which restaurants exist, and which of them the
//! user shows, in what order.
//!
//! The catalogue comes from the API's `/v1/restaurants`, so restaurants can be
//! added, renamed or retired without a client update. The last one fetched is
//! cached on disk; the built-in list below is only for a first start offline.

use crate::settings::Settings;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Price parsing mode retained for legacy formatting helpers.
pub enum Provider {
    LunchApi,
    Compass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// One restaurant in the catalogue.
pub struct Restaurant {
    pub code: &'static str,
    /// The Finnish name, also used when no English one is given.
    pub name: &'static str,
    pub name_en: &'static str,
    pub provider: Provider,
    pub url: Option<&'static str>,
}

impl Restaurant {
    pub fn display_name(&self, language: &str) -> &'static str {
        if language == "en" {
            self.name_en
        } else {
            self.name
        }
    }
}

/// How many restaurants the number keys reach (1–9 and 0).
pub const SHORTCUT_SLOTS: usize = 10;

const fn builtin(code: &'static str, name: &'static str, url: &'static str) -> Restaurant {
    Restaurant {
        code,
        name,
        name_en: name,
        provider: Provider::LunchApi,
        url: Some(url),
    }
}

/// The catalogue as of this release, for a first start without network.
const BUILTIN: [Restaurant; 10] = [
    builtin(
        "snellmania",
        "Snellmania",
        "https://www.compass-group.fi/ravintolat-ja-ruokalistat/foodco/kaupungit/kuopio/ita-suomen-yliopistosnellmania/",
    ),
    builtin(
        "cafe-snellari",
        "Cafe Snellari",
        "https://www.compass-group.fi/ravintolat-ja-ruokalistat/foodco/kaupungit/kuopio/cafe-snellari/",
    ),
    builtin(
        "canthia",
        "Canthia",
        "https://www.compass-group.fi/ravintolat-ja-ruokalistat/foodco/kaupungit/kuopio/ita-suomen-yliopistocanthia/",
    ),
    builtin(
        "tietoteknia",
        "Tietoteknia",
        "https://www.compass-group.fi/ravintolat-ja-ruokalistat/foodco/kaupungit/kuopio/tietoteknia/",
    ),
    builtin(
        "hyva-huomen-bioteknia",
        "Hyvä Huomen Bioteknia",
        "https://hyvahuomen.fi/bioteknia/",
    ),
    builtin(
        "antell-round",
        "Antell Round",
        "https://antell.fi/lounas/kuopio/round/",
    ),
    builtin(
        "antell-highway",
        "Antell Highway",
        "https://antell.fi/lounas/kuopio/highway/",
    ),
    builtin(
        "mediteknia",
        "Mediteknia",
        "https://www.compass-group.fi/ravintolat-ja-ruokalistat/foodco/kaupungit/kuopio/ita-suomen-yliopisto-mediteknia/",
    ),
    builtin(
        "pranzeria-sorrento",
        "Pranzeria Sorrento",
        "https://www.sorrento.fi/pranzeria/",
    ),
    builtin(
        "caari",
        "Caari",
        "https://www.compass-group.fi/ravintolat-ja-ruokalistat/foodco/kaupungit/kuopio/caari/",
    ),
];

static CATALOG: OnceLock<RwLock<Vec<Restaurant>>> = OnceLock::new();

fn catalog_lock() -> &'static RwLock<Vec<Restaurant>> {
    CATALOG.get_or_init(|| {
        let cached = std::fs::read_to_string(catalog_cache_path())
            .ok()
            .and_then(|raw| parse_catalog(&raw));
        RwLock::new(cached.unwrap_or_else(|| BUILTIN.to_vec()))
    })
}

/// Every restaurant the API offers, in the API's order.
pub fn catalog() -> Vec<Restaurant> {
    catalog_lock().read().map(|c| c.clone()).unwrap_or_default()
}

/// Strings live as long as the app, so restaurants stay `Copy`. Each distinct
/// string is kept once, so refreshing an unchanged catalogue costs nothing.
fn intern(value: &str) -> &'static str {
    static STRINGS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = STRINGS
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .unwrap();
    if let Some(found) = set.get(value) {
        return found;
    }
    let leaked: &'static str = Box::leak(value.to_string().into_boxed_str());
    set.insert(leaked);
    leaked
}

/// Reads a `/v1/restaurants` body. `None` when it isn't a usable catalogue.
pub fn parse_catalog(raw: &str) -> Option<Vec<Restaurant>> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let entries = value.get("restaurants")?.as_array()?;
    let mut list: Vec<(i64, Restaurant)> = Vec::new();
    let mut seen = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(id) = entry.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        let name = entry.get("name");
        let fi = name
            .and_then(|n| n.get("fi"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let en = name
            .and_then(|n| n.get("en"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let fi = fi.or(en).unwrap_or(id);
        let en = en.unwrap_or(fi);
        let url = entry
            .get("websiteUrl")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(intern);
        let order = entry
            .get("order")
            .and_then(|v| v.as_i64())
            .unwrap_or(index as i64 + 1_000);
        list.push((
            order,
            Restaurant {
                code: intern(id),
                name: intern(fi),
                name_en: intern(en),
                provider: Provider::LunchApi,
                url,
            },
        ));
    }
    if list.is_empty() {
        return None;
    }
    list.sort_by_key(|(order, _)| *order);
    Some(list.into_iter().map(|(_, r)| r).collect())
}

fn catalog_cache_path() -> std::path::PathBuf {
    crate::cache::cache_dir().join("restaurants.json")
}

/// Swaps in a freshly fetched catalogue. Returns whether anything changed.
pub fn install_catalog(raw: &str) -> bool {
    let Some(list) = parse_catalog(raw) else {
        return false;
    };
    let _ = std::fs::create_dir_all(crate::cache::cache_dir());
    let _ = std::fs::write(catalog_cache_path(), raw);
    let Ok(mut current) = catalog_lock().write() else {
        return false;
    };
    if *current == list {
        return false;
    }
    *current = list;
    true
}

/// Brings the user's order and hidden list up to date with the catalogue and
/// keeps the selection on a shown restaurant. Returns whether it changed.
///
/// A first run shows the catalogue's first ten, one per number key; any more
/// start hidden. Later, a restaurant new to the catalogue goes at the end,
/// shown unless ten are already shown.
pub fn reconcile(settings: &mut Settings) -> bool {
    reconcile_with(settings, &catalog())
}

fn reconcile_with(settings: &mut Settings, catalog: &[Restaurant]) -> bool {
    let mut changed = false;
    for restaurant in catalog {
        if settings.restaurant_order.iter().any(|c| c == restaurant.code) {
            continue;
        }
        let shown = settings
            .restaurant_order
            .iter()
            .filter(|c| catalog.iter().any(|r| r.code == c.as_str()))
            .filter(|c| !settings.hidden_restaurants.contains(c))
            .count();
        settings.restaurant_order.push(restaurant.code.to_string());
        let already_full = shown >= SHORTCUT_SLOTS;
        if already_full && !settings.hidden_restaurants.iter().any(|c| c == restaurant.code) {
            settings.hidden_restaurants.push(restaurant.code.to_string());
        }
        changed = true;
    }

    // Never leave the menu empty.
    if visible_with(settings, catalog).is_empty() {
        if let Some(first) = settings
            .restaurant_order
            .iter()
            .find(|c| catalog.iter().any(|r| r.code == c.as_str()))
            .cloned()
        {
            settings.hidden_restaurants.retain(|c| *c != first);
            changed = true;
        }
    }

    let code = permanent_restaurant_id(&settings.restaurant_code).to_string();
    let visible = visible_with(settings, catalog);
    if !visible.iter().any(|r| r.code == code) {
        if let Some(first) = visible.first() {
            settings.restaurant_code = first.code.to_string();
            changed = true;
        }
    }
    changed
}

fn ordered_with(settings: &Settings, catalog: &[Restaurant]) -> Vec<(Restaurant, bool)> {
    let mut out: Vec<(Restaurant, bool)> = Vec::with_capacity(catalog.len());
    let hidden = |code: &str| settings.hidden_restaurants.iter().any(|c| c == code);
    for code in &settings.restaurant_order {
        if let Some(r) = catalog.iter().find(|r| r.code == code.as_str()) {
            if !out.iter().any(|(o, _)| o.code == r.code) {
                out.push((*r, !hidden(r.code)));
            }
        }
    }
    // Not reconciled yet: the rest in the catalogue's order.
    for r in catalog {
        if !out.iter().any(|(o, _)| o.code == r.code) {
            out.push((*r, !hidden(r.code)));
        }
    }
    out
}

fn visible_with(settings: &Settings, catalog: &[Restaurant]) -> Vec<Restaurant> {
    ordered_with(settings, catalog)
        .into_iter()
        .filter(|(_, shown)| *shown)
        .map(|(r, _)| r)
        .collect()
}

/// Every restaurant in the user's order, with whether it is shown.
pub fn ordered_restaurants(settings: &Settings) -> Vec<(Restaurant, bool)> {
    ordered_with(settings, &catalog())
}

/// The shown restaurants in the user's order: the popup's pages, dots and
/// number keys.
pub fn available_restaurants(settings: &Settings) -> Vec<Restaurant> {
    let catalog = catalog();
    let visible = visible_with(settings, &catalog);
    if visible.is_empty() {
        catalog
    } else {
        visible
    }
}

/// A key that changes whenever the shown list or its names change, for
/// layout caches.
pub fn selection_key(settings: &Settings) -> String {
    let mut key = String::new();
    for r in available_restaurants(settings) {
        key.push_str(r.code);
        key.push('\u{1}');
        key.push_str(r.display_name(&settings.language));
        key.push('\u{2}');
    }
    key
}

/// Shows or hides a restaurant. The last shown one stays shown.
pub fn toggle_hidden(settings: &mut Settings, code: &str) {
    if let Some(i) = settings.hidden_restaurants.iter().position(|c| c == code) {
        settings.hidden_restaurants.remove(i);
    } else {
        let shown = available_restaurants(settings);
        if shown.len() <= 1 && shown.iter().any(|r| r.code == code) {
            return;
        }
        settings.hidden_restaurants.push(code.to_string());
    }
    reconcile(settings);
}

/// Moves a restaurant one place up (-1) or down (+1) among those in the
/// catalogue.
pub fn move_restaurant(settings: &mut Settings, code: &str, delta: i32) {
    reconcile(settings);
    let catalog = catalog();
    let listed: Vec<usize> = settings
        .restaurant_order
        .iter()
        .enumerate()
        .filter(|(_, c)| catalog.iter().any(|r| r.code == c.as_str()))
        .map(|(i, _)| i)
        .collect();
    let Some(pos) = listed
        .iter()
        .position(|&i| settings.restaurant_order[i] == code)
    else {
        return;
    };
    let target = pos as i32 + delta;
    if target < 0 || target >= listed.len() as i32 {
        return;
    }
    settings
        .restaurant_order
        .swap(listed[pos], listed[target as usize]);
}

/// Resolves a restaurant code, falling back to the first in the catalogue.
pub fn restaurant_for_code(code: &str) -> Restaurant {
    let code = permanent_restaurant_id(code);
    let catalog = catalog();
    catalog
        .iter()
        .copied()
        .find(|r| r.code == code)
        .or_else(|| catalog.first().copied())
        .unwrap_or(BUILTIN[0])
}

/// Maps identifiers persisted by pre-API releases to the public API IDs.
pub fn permanent_restaurant_id(code: &str) -> &str {
    match code {
        "0437" => "snellmania",
        "snellari-rss" => "cafe-snellari",
        "0436" => "canthia",
        "0439" => "tietoteknia",
        "huomen-bioteknia" => "hyva-huomen-bioteknia",
        "043601" => "mediteknia",
        "pranzeria-html" => "pranzeria-sorrento",
        "3488" => "caari",
        _ => code,
    }
}

/// The restaurant a number key goes to, if there is one.
pub fn restaurant_for_shortcut_index(index: usize, settings: &Settings) -> Option<Restaurant> {
    available_restaurants(settings).get(index).copied()
}

/// The API accepts the same language keys as the UI.
pub fn effective_fetch_language(_restaurant: Restaurant, requested_language: &str) -> String {
    requested_language.to_string()
}

/// Returns the stable provider key used in cache filenames and logging.
pub fn provider_key(provider: Provider) -> &'static str {
    match provider {
        Provider::LunchApi => "lunch-api",
        Provider::Compass => "compass",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(code: &'static str) -> Restaurant {
        builtin(code, code, "https://example.com/")
    }

    fn codes(list: &[Restaurant]) -> Vec<&'static str> {
        list.iter().map(|r| r.code).collect()
    }

    #[test]
    fn builtin_order_matches_the_api() {
        assert_eq!(
            codes(&BUILTIN),
            vec![
                "snellmania",
                "cafe-snellari",
                "canthia",
                "tietoteknia",
                "hyva-huomen-bioteknia",
                "antell-round",
                "antell-highway",
                "mediteknia",
                "pranzeria-sorrento",
                "caari"
            ]
        );
    }

    #[test]
    fn first_run_shows_ten_and_hides_the_rest() {
        let catalog: Vec<Restaurant> = [
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l",
        ]
        .into_iter()
        .map(r)
        .collect();
        let mut s = Settings::default();
        s.restaurant_code = "a".into();
        assert!(reconcile_with(&mut s, &catalog));
        assert_eq!(visible_with(&s, &catalog).len(), 10);
        assert_eq!(s.hidden_restaurants, vec!["k", "l"]);
    }

    #[test]
    fn new_restaurants_join_at_the_end_and_removed_ones_keep_their_place() {
        let mut s = Settings::default();
        s.restaurant_code = "b".into();
        let first: Vec<Restaurant> = ["a", "b", "c"].into_iter().map(r).collect();
        reconcile_with(&mut s, &first);
        s.restaurant_order = vec!["c".into(), "a".into(), "b".into()];
        s.hidden_restaurants = vec!["a".into()];

        // "b" retired, "d" added.
        let next: Vec<Restaurant> = ["a", "c", "d"].into_iter().map(r).collect();
        reconcile_with(&mut s, &next);
        assert_eq!(codes(&visible_with(&s, &next)), vec!["c", "d"]);
        // The selection moved off the retired one.
        assert_eq!(s.restaurant_code, "c");

        // "b" returns where it was, still shown.
        reconcile_with(&mut s, &first);
        assert_eq!(codes(&visible_with(&s, &first)), vec!["c", "b"]);
    }

    #[test]
    fn parses_the_api_catalogue_in_its_order() {
        let raw = r#"{"restaurants":[
            {"id":"b","order":2,"name":{"fi":"Bee","en":"B"},"websiteUrl":null},
            {"id":"a","order":1,"name":{"fi":"Aa","en":""},"websiteUrl":"https://a.fi/"}
        ]}"#;
        let list = parse_catalog(raw).unwrap();
        assert_eq!(codes(&list), vec!["a", "b"]);
        assert_eq!(list[0].name_en, "Aa");
        assert_eq!(list[1].display_name("en"), "B");
        assert_eq!(list[1].url, None);
        assert!(parse_catalog(r#"{"restaurants":[]}"#).is_none());
    }

    #[test]
    fn legacy_ids_resolve_to_permanent_ids() {
        assert_eq!(permanent_restaurant_id("0439"), "tietoteknia");
        assert_eq!(permanent_restaurant_id("pranzeria-html"), "pranzeria-sorrento");
    }
}
