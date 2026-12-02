//! Cache and cached-layout helpers used by popup sizing.

use super::text::measure_lines_layout;
use super::*;

pub(in crate::popup) fn invalidate_layout_budget_cache() {
    let budget_cache = POPUP_LINE_BUDGET_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = budget_cache.lock() {
        *guard = None;
    }

    let signature_cache = POPUP_LINE_SIGNATURE_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = signature_cache.lock() {
        *guard = None;
    }

    let desired_size_cache = POPUP_DESIRED_SIZE_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = desired_size_cache.lock() {
        guard.clear();
    }
}

pub(super) fn popup_cached_layout_budget(
    state: &AppState,
    hdc: HDC,
    normal_font: HFONT,
    bullet_width: i32,
    bold_font: HFONT,
    small_font: HFONT,
    small_bold_font: HFONT,
    dpi_y: i32,
) -> CachedLayoutBudget {
    // Cache the largest wrapped layout seen in today's cached menus so popup
    // size stays stable while the user switches between restaurants.
    let today_key = local_today_key();
    let key = line_budget_key(&state.settings, &today_key, dpi_y);
    let signatures = cache_signatures(&state.settings, &key);
    if let Some(budget) = cached_line_budget(&key, &signatures) {
        return budget;
    }

    let budget = max_today_cached_layout_budget(
        state,
        &today_key,
        hdc,
        normal_font,
        bullet_width,
        bold_font,
        small_font,
        small_bold_font,
        dpi_y,
    );
    update_line_budget_cache(key, signatures, budget);
    budget
}

fn line_budget_key(settings: &Settings, today_key: &str, dpi_y: i32) -> PopupLineBudgetKey {
    PopupLineBudgetKey {
        today_key: today_key.to_string(),
        language: settings.language.clone(),
        theme: settings.theme.clone(),
        widget_scale: settings.widget_scale.clone(),
        dpi_y,
        restaurant_selection: crate::restaurant::selection_key(&settings),
        show_prices: settings.show_prices,
        show_student_price: settings.show_student_price,
        show_staff_price: settings.show_staff_price,
        show_guest_price: settings.show_guest_price,
        show_price_group_names: settings.show_price_group_names,
        lunch_item_display_mode: settings.lunch_item_display_mode,
        show_allergens: settings.show_allergens,
        highlight_gluten_free: settings.highlight_gluten_free,
        highlight_veg: settings.highlight_veg,
        highlight_lactose_free: settings.highlight_lactose_free,
        hours_as_status: settings.hours_as_status,
    }
}

fn cache_signatures(
    settings: &Settings,
    key: &PopupLineBudgetKey,
) -> Vec<RestaurantCacheSignature> {
    let cache = POPUP_LINE_SIGNATURE_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some(entry) = guard.as_ref() {
            if entry.key == *key {
                return entry.signatures.clone();
            }
        }
    }

    let mut signatures = Vec::new();
    for restaurant in available_restaurants(&settings) {
        let mtime_ms =
            crate::cache::cache_mtime_ms(restaurant.provider, restaurant.code, &settings.language)
                .unwrap_or(-1);
        signatures.push(RestaurantCacheSignature {
            code: restaurant.code.to_string(),
            mtime_ms,
        });
    }

    if let Ok(mut guard) = cache.lock() {
        *guard = Some(PopupLineSignatureCache {
            key: key.clone(),
            signatures: signatures.clone(),
        });
    }

    signatures
}

fn cached_line_budget(
    key: &PopupLineBudgetKey,
    signatures: &[RestaurantCacheSignature],
) -> Option<CachedLayoutBudget> {
    let cache = POPUP_LINE_BUDGET_CACHE.get_or_init(|| Mutex::new(None));
    let guard = cache.lock().ok()?;
    let entry = guard.as_ref()?;
    if entry.key == *key && entry.signatures == signatures {
        Some(CachedLayoutBudget {
            max_wrapped_lines: entry.max_wrapped_lines,
            max_content_width_px: entry.max_content_width_px,
            max_extra_height_px: entry.max_extra_height_px,
        })
    } else {
        None
    }
}

fn update_line_budget_cache(
    key: PopupLineBudgetKey,
    signatures: Vec<RestaurantCacheSignature>,
    budget: CachedLayoutBudget,
) {
    let cache = POPUP_LINE_BUDGET_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(PopupLineBudgetCache {
            key,
            signatures,
            max_wrapped_lines: budget.max_wrapped_lines,
            max_content_width_px: budget.max_content_width_px,
            max_extra_height_px: budget.max_extra_height_px,
        });
    }
}

pub(super) fn desired_size_cache_key(
    state: &AppState,
    dpi_y: i32,
    expanded_recipe_key: Option<RecipeExpansionKey>,
) -> Option<PopupDesiredSizeKey> {
    if state.status == FetchStatus::Loading {
        return None;
    }

    Some(PopupDesiredSizeKey {
        today_key: local_today_key(),
        restaurant_code: state.settings.restaurant_code.clone(),
        status: state.status,
        error_message: state.error_message.clone(),
        stale_network_error: state.stale_network_error,
        stale_date: state.stale_date,
        expanded_recipe_key,
        restaurant_selection: crate::restaurant::selection_key(&state.settings),
        show_restaurant_index_numbers: state.settings.show_restaurant_index_numbers,
        language: state.settings.language.clone(),
        theme: state.settings.theme.clone(),
        widget_scale: state.settings.widget_scale.clone(),
        dpi_y,
        show_prices: state.settings.show_prices,
        show_student_price: state.settings.show_student_price,
        show_staff_price: state.settings.show_staff_price,
        show_guest_price: state.settings.show_guest_price,
        show_price_group_names: state.settings.show_price_group_names,
        lunch_item_display_mode: state.settings.lunch_item_display_mode,
        show_allergens: state.settings.show_allergens,
        highlight_gluten_free: state.settings.highlight_gluten_free,
        highlight_veg: state.settings.highlight_veg,
        highlight_lactose_free: state.settings.highlight_lactose_free,
        hours_as_status: state.settings.hours_as_status,
    })
}

pub(super) fn cached_desired_size(key: &PopupDesiredSizeKey) -> Option<(i32, i32)> {
    let cache = POPUP_DESIRED_SIZE_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let mut guard = cache.lock().ok()?;
    let index = guard.iter().position(|entry| entry.key == *key)?;
    let entry = guard.remove(index);
    let size = (entry.width, entry.height);
    guard.push(entry);
    Some(size)
}

pub(super) fn update_desired_size_cache(key: PopupDesiredSizeKey, size: (i32, i32)) {
    let cache = POPUP_DESIRED_SIZE_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = cache.lock() {
        if let Some(index) = guard.iter().position(|entry| entry.key == key) {
            guard.remove(index);
        }
        guard.push(PopupDesiredSizeCacheEntry {
            key,
            width: size.0,
            height: size.1,
        });
        while guard.len() > POPUP_DESIRED_SIZE_CACHE_LIMIT {
            guard.remove(0);
        }
    }
}

fn max_today_cached_layout_budget(
    state: &AppState,
    today_key: &str,
    hdc: HDC,
    normal_font: HFONT,
    bullet_width: i32,
    bold_font: HFONT,
    small_font: HFONT,
    small_bold_font: HFONT,
    dpi_y: i32,
) -> CachedLayoutBudget {
    let settings = &state.settings;
    let scale = popup_scale_for_dpi(settings, dpi_y);
    let mut max_wrapped_lines: Option<usize> = None;
    let mut max_content_width_px: Option<i32> = None;
    let mut max_extra_height_px: Option<i32> = None;

    for restaurant in available_restaurants(&settings) {
        let raw = match crate::cache::read_cache(
            restaurant.provider,
            restaurant.code,
            &settings.language,
        ) {
            Some(payload) => {
                crate::perf::count_layout_budget_cache_read();
                payload
            }
            None => continue,
        };

        crate::perf::count_layout_budget_cache_parse();
        let parsed = match api::parse_cached_payload(
            &raw,
            restaurant.provider,
            restaurant,
            &settings.language,
        ) {
            Ok(value) => value,
            Err(_) => continue,
        };

        // Stale-dated caches are deliberately measured too. They are still
        // rendered when the user switches to them, just with a stale notice and
        // a stale date row prepended, so skipping them here left the popup
        // sized for the fresh restaurants only and it resized on the stale one.
        // Error payloads stay out: their text is network dependent, so letting
        // them into the budget would make the size unstable for a different
        // reason.
        if !parsed.ok {
            continue;
        }

        let candidate_state =
            popup_state_from_cached_result(settings, restaurant, &parsed, today_key);
        let candidate_lines = build_lines(&candidate_state);
        let metrics = measure_lines_layout(
            hdc,
            normal_font,
            bullet_width,
            bold_font,
            small_font,
            small_bold_font,
            &candidate_lines,
            scale.max_content_width,
        );
        max_wrapped_lines = Some(
            max_wrapped_lines.map_or(metrics.wrapped_line_count, |prev| {
                prev.max(metrics.wrapped_line_count)
            }),
        );
        max_content_width_px = Some(
            max_content_width_px.map_or(metrics.required_content_width, |prev| {
                prev.max(metrics.required_content_width)
            }),
        );
        max_extra_height_px = Some(max_extra_height_px.map_or(metrics.extra_height_px, |prev| {
            prev.max(metrics.extra_height_px)
        }));
    }

    CachedLayoutBudget {
        max_wrapped_lines,
        max_content_width_px,
        max_extra_height_px,
    }
}

fn popup_state_from_cached_result(
    settings: &Settings,
    restaurant: Restaurant,
    parsed: &api::FetchOutput,
    today_key: &str,
) -> AppState {
    let restaurant_name = if parsed.restaurant_name.is_empty() {
        restaurant.display_name(&settings.language).to_string()
    } else {
        parsed.restaurant_name.clone()
    };

    AppState {
        settings: settings.clone(),
        status: if parsed.ok {
            FetchStatus::Ok
        } else {
            FetchStatus::Error
        },
        loading_started_epoch_ms: 0,
        error_message: parsed.error_message.clone(),
        stale_network_error: false,
        today_menu: parsed.today_menu.clone(),
        restaurant_name,
        restaurant_url: parsed.restaurant_url.clone(),
        raw_payload: String::new(),
        provider: restaurant.provider,
        payload_date: parsed.payload_date.clone(),
        stale_date: !parsed.payload_date.is_empty() && parsed.payload_date != today_key,
        api_stale: parsed.is_stale,
    }
}

fn local_today_key() -> String {
    let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
    let date = now.date();
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        date.month() as u8,
        date.day()
    )
}

#[cfg(test)]
mod tests {
    use super::{desired_size_cache_key, popup_state_from_cached_result};
    use crate::restaurant::{restaurant_for_code, Provider};
    use crate::settings::Settings;
    use crate::state::{AppState, FetchStatus};

    fn cached_output(payload_date: &str) -> crate::api::FetchOutput {
        crate::api::FetchOutput {
            ok: true,
            is_stale: false,
            error_message: String::new(),
            today_menu: None,
            restaurant_name: "Canthia".to_string(),
            restaurant_url: String::new(),
            provider: Provider::LunchApi,
            raw_json: String::new(),
            payload_date: payload_date.to_string(),
        }
    }

    /// The layout budget scans every restaurant's cache so the popup keeps one
    /// size while switching. Yesterday's caches are scanned too, and they render
    /// a stale notice plus a stale date row, so the candidate state measured for
    /// them has to carry `stale_date`. It did not reach this function at all
    /// while a date guard skipped stale caches, and the popup grew a couple of
    /// lines on whichever restaurant had gone stale.
    #[test]
    fn cached_budget_state_marks_stale_dated_payloads() {
        let settings = Settings::default();
        let restaurant = restaurant_for_code("canthia");

        let fresh = popup_state_from_cached_result(
            &settings,
            restaurant,
            &cached_output("2026-08-02"),
            "2026-08-02",
        );
        assert!(!fresh.stale_date);

        let stale = popup_state_from_cached_result(
            &settings,
            restaurant,
            &cached_output("2026-08-01"),
            "2026-08-02",
        );
        assert!(stale.stale_date);
        assert_eq!(stale.status, FetchStatus::Ok);
    }

    #[test]
    fn desired_size_key_tracks_status_and_restaurant_line_inputs() {
        let base = test_state();
        let base_key = desired_size_cache_key(&base, 96, None).unwrap();

        let mut different_restaurant = base.clone();
        different_restaurant.settings.restaurant_code = "tietoteknia".to_string();
        assert_ne!(
            base_key,
            desired_size_cache_key(&different_restaurant, 96, None).unwrap()
        );

        let mut stale = base.clone();
        stale.status = FetchStatus::Stale;
        stale.stale_network_error = true;
        stale.stale_date = true;
        assert_ne!(base_key, desired_size_cache_key(&stale, 96, None).unwrap());

        let mut error = base.clone();
        error.status = FetchStatus::Error;
        error.error_message = "provider failed".to_string();
        assert_ne!(base_key, desired_size_cache_key(&error, 96, None).unwrap());
    }

    /// Index numbers append " (n/total)" to every title, widening the header
    /// and so the popup. Left out of the key, sizes cached before the toggle
    /// were served next to freshly computed ones and the popup resized as the
    /// user scrolled between restaurants.
    #[test]
    fn desired_size_key_tracks_restaurant_index_numbers() {
        let base = test_state();
        let base_key = desired_size_cache_key(&base, 96, None).unwrap();

        let mut numbered = base.clone();
        numbered.settings.show_restaurant_index_numbers = true;

        assert_ne!(
            base_key,
            desired_size_cache_key(&numbered, 96, None).unwrap()
        );
    }

    fn test_state() -> AppState {
        AppState {
            settings: Settings::default(),
            status: FetchStatus::Ok,
            loading_started_epoch_ms: 0,
            error_message: String::new(),
            stale_network_error: false,
            today_menu: None,
            restaurant_name: "Tietoteknia".to_string(),
            restaurant_url: String::new(),
            raw_payload: String::new(),
            provider: Provider::LunchApi,
            payload_date: String::new(),
            stale_date: false,
            api_stale: false,
        }
    }
}
