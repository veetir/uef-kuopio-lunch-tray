#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::api::{self, FetchContext, FetchMode, FetchReason};
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::app::App;
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::format::{
    date_and_time_line, menu_heading_for_restaurant, normalize_text, split_component_suffix,
    text_for, PriceGroups,
};
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::log;
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::popup;
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::restaurant::restaurant_for_code;
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::settings::{load_settings, Settings};
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::tray;
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::util::to_wstring;
#[cfg(not(all(feature = "bench", not(windows))))]
use lunch_tray::winmsg;
#[cfg(not(all(feature = "bench", not(windows))))]
use windows::core::PCWSTR;
#[cfg(not(all(feature = "bench", not(windows))))]
use windows::Win32::Foundation::HWND;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{LPARAM, WPARAM};
#[cfg(not(all(feature = "bench", not(windows))))]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(target_os = "windows")]
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, MUTEX_ALL_ACCESS};
#[cfg(not(all(feature = "bench", not(windows))))]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, TranslateMessage, MSG, SW_HIDE,
    WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_THICKFRAME,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

#[cfg(all(feature = "bench", not(windows)))]
fn main() {}

#[cfg(not(all(feature = "bench", not(windows))))]
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let print_today = args.iter().any(|a| a == "--print-today");
    let no_tray = args.iter().any(|a| a == "--no-tray");
    #[cfg(all(feature = "perf-counters", target_os = "windows"))]
    let gdi_batch_limit = requested_gdi_batch_limit(&args);
    // Both migrations run before anything reads app data, and both are no-ops
    // after the first 1.4.3 launch. See `settings::migrate_legacy_data_dir`.
    lunch_tray::settings::migrate_legacy_data_dir();
    lunch_tray::startup::migrate_legacy_run_value();
    let boot_settings = load_settings();
    log::set_enabled(boot_settings.enable_logging);

    if print_today {
        ensure_console();
        return print_today_menu_with_settings(&boot_settings);
    }

    // Runs before the single-instance guard on purpose: snapshots never show a
    // window or a tray icon, so they can run next to an installed copy.
    #[cfg(target_os = "windows")]
    if let Some(out_dir) = arg_value(&args, "--render-png") {
        ensure_console();
        if args.iter().any(|a| a == "--stock-accent") {
            popup::use_stock_accent();
        }
        return render_png_snapshots(
            std::path::Path::new(&out_dir),
            arg_value(&args, "--themes").as_deref(),
            arg_value(&args, "--restaurants").as_deref(),
        );
    }

    let _single_instance_guard = match acquire_single_instance_guard() {
        Ok(Some(guard)) => Some(guard),
        Ok(None) => return Ok(()),
        Err(err) => return Err(err),
    };

    unsafe {
        log::log_line("app start");
        enable_dpi_awareness();
        #[cfg(all(feature = "perf-counters", target_os = "windows"))]
        if let Some(limit) = gdi_batch_limit {
            let previous = windows::Win32::Graphics::Gdi::GdiSetBatchLimit(limit);
            log::log_line(&format!(
                "GDI batch limit changed: previous={previous} requested={limit}"
            ));
        }
        let hinstance = GetModuleHandleW(None)?;
        winmsg::register_window_classes(hinstance.into())?;

        let app = Box::new(App::new());
        let app_ptr = Box::into_raw(app);

        let tray_class = to_wstring(winmsg::TRAY_WND_CLASS);
        let tray_hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(tray_class.as_ptr()),
            PCWSTR(to_wstring("LunchTray").as_ptr()),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            HWND(0),
            None,
            hinstance,
            Some(app_ptr as *const _ as *const _),
        );

        let popup_class = to_wstring(winmsg::POPUP_WND_CLASS);
        // WS_THICKFRAME is what makes DWM treat the popup as a window worth
        // shadowing. The popup window procedure hands the whole frame back to
        // the client area and suppresses the resize edges it would otherwise
        // bring, so the style costs nothing visually.
        let popup_style = if no_tray {
            WS_OVERLAPPEDWINDOW
        } else {
            WS_POPUP | WS_THICKFRAME
        };
        let popup_ex_style = if no_tray {
            Default::default()
        } else {
            WS_EX_TOOLWINDOW
        };
        let popup_hwnd = CreateWindowExW(
            popup_ex_style,
            PCWSTR(popup_class.as_ptr()),
            PCWSTR(to_wstring("LunchTray").as_ptr()),
            popup_style,
            0,
            0,
            0,
            0,
            HWND(0),
            None,
            hinstance,
            Some(app_ptr as *const _ as *const _),
        );

        if tray_hwnd.0 == 0 || popup_hwnd.0 == 0 {
            log::log_line("failed to create windows");
            return Err(anyhow::anyhow!("Failed to create windows"));
        }

        let app = &*app_ptr;
        app.set_hwnds(tray_hwnd, popup_hwnd);
        let _ = app.load_cache_for_current();
        winmsg::schedule_timers(tray_hwnd);
        app.maybe_refresh_on_startup();

        if !no_tray {
            match tray::add_tray_icon(tray_hwnd, winmsg::WM_TRAY_CALLBACK) {
                Ok(()) => log::log_line("tray icon added"),
                Err(err) => {
                    log::log_line(&format!("tray icon add failed: {}", err));
                    return Err(err);
                }
            }
        }

        windows::Win32::UI::WindowsAndMessaging::ShowWindow(tray_hwnd, SW_HIDE);

        // Everyone sees the first-time setup once, existing users included.
        if !no_tray && !app.settings_snapshot().has_completed_setup {
            lunch_tray::settings_window::open(app, popup::PageKind::Setup);
        }

        if no_tray {
            let state = app.snapshot();
            popup::show_popup(popup_hwnd, &state);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND(0), 0, 0).into() {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    Ok(())
}

#[cfg(all(feature = "perf-counters", target_os = "windows"))]
fn requested_gdi_batch_limit(args: &[String]) -> Option<u32> {
    args.iter().find_map(|arg| {
        arg.strip_prefix("--gdi-batch-limit=")
            .and_then(|value| value.parse().ok())
    })
}

#[cfg(target_os = "windows")]
struct SingleInstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_invalid() {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn acquire_single_instance_guard() -> anyhow::Result<Option<SingleInstanceGuard>> {
    const INSTANCE_MUTEX_NAME: &str = "Local\\UEFKuopioLunchTray.Singleton";
    let mutex_name = to_wstring(INSTANCE_MUTEX_NAME);
    if let Ok(existing_mutex) =
        unsafe { OpenMutexW(MUTEX_ALL_ACCESS, false, PCWSTR(mutex_name.as_ptr())) }
    {
        log::log_line("second instance launch detected, focusing existing instance");
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(existing_mutex);
            let class_name = to_wstring(winmsg::TRAY_WND_CLASS);
            let existing = FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null());
            if existing.0 != 0 {
                let _ = PostMessageW(existing, winmsg::WM_APP_SHOW_EXISTING, WPARAM(0), LPARAM(0));
            }
        }
        return Ok(None);
    }

    let mutex = unsafe { CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()))? };
    Ok(Some(SingleInstanceGuard(mutex)))
}

#[cfg(target_os = "windows")]
fn enable_dpi_awareness() {
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwareness, SetProcessDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, PROCESS_PER_MONITOR_DPI_AWARE,
    };

    unsafe {
        match SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) {
            Ok(()) => log::log_line("dpi awareness enabled: per-monitor v2"),
            Err(primary_err) => match SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE) {
                Ok(()) => log::log_line(&format!(
                    "dpi awareness enabled: per-monitor fallback after v2 failed: {}",
                    primary_err
                )),
                Err(fallback_err) => log::log_line(&format!(
                    "dpi awareness setup failed: per-monitor v2 error={}, fallback error={}",
                    primary_err, fallback_err
                )),
            },
        }
    }
}

#[cfg(all(not(target_os = "windows"), not(feature = "bench")))]
fn enable_dpi_awareness() {}

#[cfg(all(not(target_os = "windows"), not(feature = "bench")))]
struct SingleInstanceGuard;

#[cfg(all(not(target_os = "windows"), not(feature = "bench")))]
fn acquire_single_instance_guard() -> anyhow::Result<Option<SingleInstanceGuard>> {
    Ok(Some(SingleInstanceGuard))
}

#[cfg(target_os = "windows")]
fn ensure_console() {
    use windows::Win32::System::Console::{AllocConsole, AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            let _ = AllocConsole();
        }
    }
}

#[cfg(all(not(target_os = "windows"), not(feature = "bench")))]
fn ensure_console() {}

/// The value following `flag`, if both are present.
#[cfg(target_os = "windows")]
fn arg_value(args: &[String], flag: &str) -> Option<String> {
    let index = args.iter().position(|a| a == flag)?;
    args.get(index + 1).cloned()
}

/// `--render-png <dir> [--themes a,b|all] [--restaurants code,code|all] [--stock-accent]`
///
/// Writes `<theme>__<restaurant>.png` for every combination, rendered exactly as
/// the popup would paint it at its natural size, from the menus already in the
/// cache. Nothing is fetched and no settings are saved. `--themes` defaults to
/// the theme in settings; `all` means every built-in and custom theme.
/// `--restaurants` defaults to every enabled restaurant. `--stock-accent`
/// paints the Windows 11 look with the default blue instead of this PC's accent.
///
/// Point `LOCALAPPDATA` at a scratch folder seeded by
/// `tools/Write-MockLunchCache.ps1` for stable, menu-independent output.
#[cfg(target_os = "windows")]
fn render_png_snapshots(
    out_dir: &std::path::Path,
    themes_arg: Option<&str>,
    restaurants_arg: Option<&str>,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(out_dir)?;
    enable_dpi_awareness();
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        winmsg::register_window_classes(hinstance.into())?;
        // Leaked like the tray path's App: the popup window keeps a pointer to it.
        let app_ptr = Box::into_raw(Box::new(App::new()));
        let popup_class = to_wstring(winmsg::POPUP_WND_CLASS);
        let popup_hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            PCWSTR(popup_class.as_ptr()),
            PCWSTR(to_wstring("LunchTray").as_ptr()),
            WS_POPUP | WS_THICKFRAME,
            0,
            0,
            0,
            0,
            HWND(0),
            None,
            hinstance,
            Some(app_ptr as *const _ as *const _),
        );
        if popup_hwnd.0 == 0 {
            return Err(anyhow::anyhow!("failed to create popup window"));
        }
        let app = &*app_ptr;
        app.set_hwnds(HWND(0), popup_hwnd);

        let settings = app.snapshot().settings;
        let themes: Vec<String> = match themes_arg {
            None => vec![settings.theme.clone()],
            Some("all") => popup::BUILT_IN_THEMES
                .iter()
                .map(|t| t.to_string())
                .chain(
                    lunch_tray::custom_themes::custom_themes()
                        .into_iter()
                        .map(|t| t.name),
                )
                .collect(),
            Some(list) => list
                .split(',')
                .map(|t| lunch_tray::settings::normalize_theme(t.trim()))
                .collect(),
        };
        let enabled = lunch_tray::restaurant::available_restaurants(&settings);
        let wanted: Option<Vec<&str>> = match restaurants_arg {
            None | Some("all") => None,
            Some(list) => Some(list.split(',').map(str::trim).collect()),
        };

        // Walk the ring with `cycle_restaurant`, which, unlike `set_restaurant`,
        // does not write settings.json.
        for _ in 0..enabled.len() {
            app.cycle_restaurant(1);
            let code = app.snapshot().settings.restaurant_code;
            if let Some(wanted) = &wanted {
                if !wanted.contains(&code.as_str()) {
                    continue;
                }
            }
            let _ = app.load_cache_for_current();
            let base = app.snapshot();
            for theme in &themes {
                let mut state = base.clone();
                state.settings.theme = theme.clone();
                let path = out_dir.join(format!("{theme}__{code}.png"));
                match popup::render_png(popup_hwnd, &state, &path) {
                    Ok((w, h)) => println!("{} {}x{}", path.display(), w, h),
                    Err(err) => eprintln!("{}: {}", path.display(), err),
                }
            }
        }
    }
    render_page_snapshots(out_dir, themes_arg);
    // Drop the Direct2D/DirectWrite objects while the process is still
    // fully alive; releasing them from thread-local destructors at exit
    // crashes with STATUS_INVALID_PARAMETER.
    popup::release_back_buffer();
    Ok(())
}

/// Renders the settings page (one tall image) and each setup step, in the
/// Fluent modes asked for, in both languages.
#[cfg(target_os = "windows")]
fn render_page_snapshots(out_dir: &std::path::Path, themes_arg: Option<&str>) {
    let mut settings = load_settings();
    let modes: Vec<String> = themes_arg
        .unwrap_or("windows11-light")
        .split(',')
        .map(|t| lunch_tray::settings::normalize_theme(t.trim()))
        .filter(|t| t.starts_with("windows11-"))
        .collect();
    let custom: Vec<String> = Vec::new();
    let favorites = lunch_tray::favorites::FavoritesList {
        snippets: vec!["lohi".to_string()],
        ingredient_snippets: vec!["kerma".to_string()],
    };
    for theme in modes {
        for language in ["en", "fi"] {
            settings.theme = theme.clone();
            settings.language = language.to_string();
            let mut shots: Vec<(String, popup::PageKind, usize, i32)> = (0..popup::SETTINGS_TABS)
                .map(|tab| {
                    (
                        format!("settings{tab}"),
                        popup::PageKind::Settings,
                        tab,
                        1000,
                    )
                })
                .collect();
            for step in 0..popup::SETUP_STEPS {
                shots.push((format!("setup{step}"), popup::PageKind::Setup, step, 620));
            }
            // The settings page with the classic look picked.
            shots.push((
                "settings-classic".to_string(),
                popup::PageKind::Settings,
                2,
                1000,
            ));
            let mut classic = settings.clone();
            classic.theme = "amber".to_string();
            for (name, kind, step, height) in shots {
                let page_settings = if name == "settings-classic" {
                    &classic
                } else {
                    &settings
                };
                let mut sample = page_settings.clone();
                sample.hidden_restaurants = vec!["caari".to_string()];
                let restaurants: Vec<(String, String, bool)> =
                    lunch_tray::restaurant::ordered_restaurants(&sample)
                        .into_iter()
                        .map(|(r, shown)| {
                            (
                                r.code.to_string(),
                                r.display_name(language).to_string(),
                                shown,
                            )
                        })
                        .collect();
                let view = popup::PageView {
                    kind,
                    step,
                    scroll: 0.0,
                    mouse: None,
                    settings: page_settings,
                    startup_enabled: false,
                    restaurant_count: 6,
                    custom_themes: &custom,
                    version: env!("CARGO_PKG_VERSION"),
                    favorites: &favorites,
                    restaurants: &restaurants,
                    input: (name == "setup7").then_some((true, "korian")),
                };
                let path = out_dir.join(format!("page-{theme}-{language}-{name}.png"));
                match popup::render_page_png(&view, 480, height, 96, &path) {
                    Ok(()) => println!("{}", path.display()),
                    Err(err) => eprintln!("{}: {}", path.display(), err),
                }
            }
        }
    }
}

#[cfg(not(all(feature = "bench", not(windows))))]
fn print_today_menu_with_settings(settings: &Settings) -> anyhow::Result<()> {
    let result = api::fetch_today(
        settings,
        &FetchContext::new(FetchMode::Direct, FetchReason::PrintTodayCli),
    );
    if !result.ok {
        eprintln!(
            "{}: {}",
            text_for(&settings.language, "fetchError"),
            result.error_message
        );
        return Ok(());
    }

    let today_menu = result.today_menu;
    let date_line = date_and_time_line(today_menu.as_ref(), &settings.language);
    if !date_line.is_empty() {
        println!("{}", date_line);
    }

    let provider = restaurant_for_code(&settings.restaurant_code).provider;
    let price_groups = PriceGroups {
        student: settings.show_student_price,
        staff: settings.show_staff_price,
        guest: settings.show_guest_price,
        names: settings.show_price_group_names,
    };
    match &today_menu {
        Some(menu) => {
            if !menu.menus.is_empty() {
                for group in &menu.menus {
                    let heading = menu_heading_for_restaurant(
                        group,
                        &settings.restaurant_code,
                        provider,
                        settings.show_prices,
                        price_groups,
                    );
                    if !heading.is_empty() {
                        println!("{}", heading);
                    }
                    for component in &group.components {
                        let component = normalize_text(component);
                        if component.is_empty() {
                            continue;
                        }
                        let (main, suffix) = split_component_suffix(&component);
                        if main.is_empty() {
                            continue;
                        }
                        if !settings.show_allergens || suffix.is_empty() {
                            println!("  ▸ {}", main);
                        } else {
                            println!("  ▸ {} {}", main, suffix);
                        }
                    }
                }
            } else {
                println!("{}", text_for(&settings.language, "noMenu"));
            }
        }
        None => {
            println!("{}", text_for(&settings.language, "noMenu"));
        }
    }

    Ok(())
}
