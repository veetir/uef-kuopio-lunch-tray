//! The settings window, which also hosts the first-time setup.
//!
//! A normal top-level window with a title bar, drawn by
//! [`popup::paint_page`]. Most of what it changes goes through the tray
//! window's `WM_COMMAND` handler, the same path the tray menu used, so the
//! popup on screen follows every change.

use crate::app::App;
use crate::popup::{self, PageAction, PageKind, PageView};
use crate::settings::LunchItemDisplayMode;
use crate::tray;
use crate::util::to_wstring;
use crate::winmsg::WM_APP_SHOW_EXISTING;
use std::cell::RefCell;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, SelectObject, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SHIFT,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, LoadCursorW,
    LoadIconW, PostMessageW, RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowPos,
    SetWindowTextW, ShowWindow, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, IDC_ARROW, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_RESTORE, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETTINGCHANGE, WM_THEMECHANGED, WNDCLASSEXW,
    WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};

pub const SETTINGS_WND_CLASS: &str = "LunchTraySettingsWindow";

const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_CAPTION_COLOR: u32 = 35;

struct PageState {
    hwnd: HWND,
    app: *const App,
    kind: PageKind,
    step: usize,
    scroll: f32,
    scroll_max: f32,
    mouse: Option<(i32, i32)>,
    hits: Vec<(RECT, PageAction)>,
    down: Option<PageAction>,
    tracking: bool,
    /// The classic theme to go back to when the look is switched back.
    last_classic: String,
    /// The favourite (false) or ingredient (true) being typed, if any.
    input: Option<(bool, String)>,
}

thread_local! {
    static PAGE: RefCell<Option<PageState>> = const { RefCell::new(None) };
}

fn style() -> WINDOW_STYLE {
    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
}

fn is_fluent(theme: &str) -> bool {
    theme.starts_with("windows11")
}

pub fn register_class(hinstance: HINSTANCE) -> anyhow::Result<()> {
    unsafe {
        let class_name = to_wstring(SETTINGS_WND_CLASS);
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wndproc),
            hInstance: hinstance,
            hIcon: LoadIconW(hinstance, PCWSTR(1usize as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(anyhow::anyhow!("RegisterClassExW for settings failed"));
        }
    }
    Ok(())
}

fn window_title(kind: PageKind, fi: bool) -> String {
    match (kind, fi) {
        (PageKind::Settings, true) => "Asetukset – LunchTray".to_string(),
        (PageKind::Settings, false) => "Settings – LunchTray".to_string(),
        (PageKind::Setup, true) => "Tervetuloa – LunchTray".to_string(),
        (PageKind::Setup, false) => "Welcome – LunchTray".to_string(),
    }
}

/// Opens the window on `kind`, or brings the open one forward.
pub fn open(app: &App, kind: PageKind) {
    crate::custom_themes::reload_custom_themes();
    let existing = PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let s = p.as_mut()?;
        if kind == PageKind::Setup && s.kind != PageKind::Setup {
            s.kind = PageKind::Setup;
            s.step = 0;
            s.scroll = 0.0;
        }
        Some(s.hwnd)
    });
    unsafe {
        if let Some(hwnd) = existing {
            sync_title(hwnd, app);
            ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
            InvalidateRect(hwnd, None, false);
            return;
        }

        let settings = app.settings_snapshot();
        let last_classic = if is_fluent(&settings.theme) {
            "dark".to_string()
        } else {
            settings.theme.clone()
        };
        PAGE.with(|p| {
            *p.borrow_mut() = Some(PageState {
                hwnd: HWND(0),
                app: app as *const App,
                kind,
                step: 0,
                scroll: 0.0,
                scroll_max: 0.0,
                mouse: None,
                hits: Vec::new(),
                down: None,
                tracking: false,
                last_classic,
                input: None,
            })
        });

        let Ok(hinstance) = GetModuleHandleW(None) else {
            PAGE.with(|p| *p.borrow_mut() = None);
            return;
        };
        let class_name = to_wstring(SETTINGS_WND_CLASS);
        let title = to_wstring(&window_title(kind, settings.language == "fi"));
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            style(),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            HWND(0),
            None,
            hinstance,
            None,
        );
        if hwnd.0 == 0 {
            PAGE.with(|p| *p.borrow_mut() = None);
            return;
        }
        PAGE.with(|p| {
            if let Some(s) = p.borrow_mut().as_mut() {
                s.hwnd = hwnd;
            }
        });
        apply_chrome(hwnd, app);
        place(hwnd);
        ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Closes the window if it is open.
pub fn close() {
    let hwnd = PAGE.with(|p| p.borrow().as_ref().map(|s| s.hwnd));
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

/// Sizes the window for its DPI and centres it on the cursor's monitor.
unsafe fn place(hwnd: HWND) {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let f = dpi as f32 / 96.0;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: (popup::PAGE_WIDTH * f).round() as i32,
        bottom: (popup::PAGE_HEIGHT * f).round() as i32,
    };
    let _ = AdjustWindowRectExForDpi(&mut r, style(), false, WINDOW_EX_STYLE::default(), dpi);
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let mut cursor = POINT::default();
    let _ = GetCursorPos(&mut cursor);
    let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (x, y) = if GetMonitorInfoW(monitor, &mut info).as_bool() {
        let work = info.rcWork;
        (
            work.left + ((work.right - work.left) - w) / 2,
            work.top + (((work.bottom - work.top) - h) / 2).max(0),
        )
    } else {
        (CW_USEDEFAULT, CW_USEDEFAULT)
    };
    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
}

/// Matches the title bar to the page: dark or light, the page's colour.
unsafe fn apply_chrome(hwnd: HWND, app: &App) {
    let (dark, surface) = popup::page_chrome(&app.settings_snapshot());
    let dark = BOOL::from(dark);
    let _ = DwmSetWindowAttribute(
        hwnd,
        windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_USE_IMMERSIVE_DARK_MODE as i32),
        &dark as *const BOOL as *const _,
        std::mem::size_of::<BOOL>() as u32,
    );
    let color: COLORREF = surface;
    let _ = DwmSetWindowAttribute(
        hwnd,
        windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_CAPTION_COLOR as i32),
        &color as *const COLORREF as *const _,
        std::mem::size_of::<COLORREF>() as u32,
    );
}

unsafe fn sync_title(hwnd: HWND, app: &App) {
    let kind = PAGE.with(|p| p.borrow().as_ref().map(|s| s.kind));
    if let Some(kind) = kind {
        let fi = app.settings_snapshot().language == "fi";
        let title = to_wstring(&window_title(kind, fi));
        let _ = SetWindowTextW(hwnd, PCWSTR(title.as_ptr()));
    }
}

fn app_ptr() -> Option<*const App> {
    PAGE.with(|p| p.borrow().as_ref().map(|s| s.app))
}

fn hit_at(x: i32, y: i32) -> Option<(usize, PageAction)> {
    PAGE.with(|p| {
        let p = p.borrow();
        let s = p.as_ref()?;
        s.hits
            .iter()
            .enumerate()
            .rev()
            .find(|(_, (r, _))| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(i, (_, a))| (i, a.clone()))
    })
}

fn scroll_by(hwnd: HWND, delta: f32) {
    let changed = PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let Some(s) = p.as_mut() else { return false };
        let next = (s.scroll + delta).clamp(0.0, s.scroll_max);
        let changed = (next - s.scroll).abs() > 0.1;
        s.scroll = next;
        changed
    });
    if changed {
        unsafe {
            InvalidateRect(hwnd, None, false);
        }
    }
}

fn dpi_scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd).max(96) as f32 / 96.0 }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let Some(app) = app_ptr() else {
        EndPaint(hwnd, &ps);
        return;
    };
    let app = &*app;
    let settings = app.settings_snapshot();
    let custom: Vec<String> = crate::custom_themes::custom_themes()
        .into_iter()
        .map(|t| t.name)
        .collect();
    let restaurant_count = crate::restaurant::available_restaurants(&settings).len();
    let startup_enabled = crate::startup::is_enabled();
    let favorites = crate::favorites::load_favorites();
    let restaurants = restaurant_rows(&settings);
    let (kind, step, scroll, mouse, input) = PAGE.with(|p| {
        let p = p.borrow();
        let s = p.as_ref().unwrap();
        (s.kind, s.step, s.scroll, s.mouse, s.input.clone())
    });

    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w > 0 && h > 0 {
        let mem = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(mem, bmp);
        let view = PageView {
            kind,
            step,
            scroll,
            mouse,
            settings: &settings,
            startup_enabled,
            restaurant_count,
            custom_themes: &custom,
            version: env!("CARGO_PKG_VERSION"),
            favorites: &favorites,
            restaurants: &restaurants,
            input: input.as_ref().map(|(k, t)| (*k, t.as_str())),
        };
        let dpi = GetDpiForWindow(hwnd).max(96);
        if let Some(result) = popup::paint_page(mem, &rc, dpi, &view) {
            let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            let overshoot = PAGE.with(|p| {
                let mut p = p.borrow_mut();
                let s = p.as_mut().unwrap();
                s.hits = result.hits;
                s.scroll_max = result.scroll_max;
                let over = s.scroll > s.scroll_max + 0.5;
                if over {
                    s.scroll = s.scroll_max;
                }
                over
            });
            if overshoot {
                // The content got shorter (a section hid); draw again in range.
                InvalidateRect(hwnd, None, false);
            }
        }
        SelectObject(mem, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
    }
    EndPaint(hwnd, &ps);
}

/// The restaurant list as the page shows it: code, name and whether shown.
pub fn restaurant_rows(settings: &crate::settings::Settings) -> Vec<(String, String, bool)> {
    crate::restaurant::ordered_restaurants(settings)
        .into_iter()
        .map(|(r, shown)| {
            (
                r.code.to_string(),
                r.display_name(&settings.language).to_string(),
                shown,
            )
        })
        .collect()
}

/// Sends a tray menu command, which applies it and updates the popup.
fn command(app: &App, cmd: u16) {
    unsafe {
        SendMessageW(app.hwnd_tray(), WM_COMMAND, WPARAM(cmd as usize), LPARAM(0));
    }
}

/// Saves what was typed, if anything, and closes the field.
fn commit_input(hwnd: HWND, app: &App) {
    let typed = PAGE.with(|p| p.borrow_mut().as_mut().and_then(|s| s.input.take()));
    if let Some((ingredient, text)) = typed {
        if !text.trim().is_empty() {
            let _ = crate::favorites::add_snippet(&text, ingredient);
            popup::favorites_changed();
            command(app, tray::CMD_SETTINGS_CHANGED);
        }
        unsafe {
            InvalidateRect(hwnd, None, false);
        }
    }
}

fn input_open() -> bool {
    PAGE.with(|p| p.borrow().as_ref().is_some_and(|s| s.input.is_some()))
}

fn apply(hwnd: HWND, app: &App, action: PageAction) {
    if let PageAction::StartInput(ingredient) = action {
        let switching = PAGE.with(|p| {
            p.borrow()
                .as_ref()
                .is_some_and(|s| s.input.as_ref().is_some_and(|(k, _)| *k != ingredient))
        });
        if switching {
            commit_input(hwnd, app);
        }
        PAGE.with(|p| {
            if let Some(s) = p.borrow_mut().as_mut() {
                if s.input.is_none() {
                    s.input = Some((ingredient, String::new()));
                }
            }
        });
        unsafe {
            InvalidateRect(hwnd, None, false);
        }
        return;
    }
    // Clicking anything else keeps what was typed.
    commit_input(hwnd, app);
    let settings = app.settings_snapshot();
    let mut reset_scroll = false;
    match action {
        PageAction::Language(lang) => command(
            app,
            if lang == "fi" {
                tray::CMD_LANGUAGE_FI
            } else {
                tray::CMD_LANGUAGE_EN
            },
        ),
        PageAction::ToggleStartup => command(app, tray::CMD_TOGGLE_STARTUP),
        PageAction::RefreshMinutes(minutes) => command(
            app,
            match minutes {
                0 => tray::CMD_REFRESH_OFF,
                60 => tray::CMD_REFRESH_60,
                240 => tray::CMD_REFRESH_240,
                _ => tray::CMD_REFRESH_1440,
            },
        ),
        PageAction::RunSetup => {
            PAGE.with(|p| {
                if let Some(s) = p.borrow_mut().as_mut() {
                    s.kind = PageKind::Setup;
                    s.step = 0;
                }
            });
            reset_scroll = true;
        }
        PageAction::Look(fluent) => {
            if fluent != is_fluent(&settings.theme) {
                let theme = if fluent {
                    PAGE.with(|p| {
                        if let Some(s) = p.borrow_mut().as_mut() {
                            s.last_classic = settings.theme.clone();
                        }
                    });
                    "windows11".to_string()
                } else {
                    PAGE.with(|p| p.borrow().as_ref().map(|s| s.last_classic.clone()))
                        .unwrap_or_else(|| "dark".to_string())
                };
                app.set_theme(&theme);
                command(app, tray::CMD_SETTINGS_CHANGED);
            }
        }
        PageAction::Theme(name) => {
            app.set_theme(&name);
            command(app, tray::CMD_SETTINGS_CHANGED);
        }
        PageAction::Scale(value) => command(
            app,
            match value {
                "small" => tray::CMD_WIDGET_SCALE_SMALL,
                "large" => tray::CMD_WIDGET_SCALE_LARGE,
                _ => tray::CMD_WIDGET_SCALE_NORMAL,
            },
        ),
        PageAction::ToggleAnimations => command(app, tray::CMD_TOGGLE_ANIMATIONS),
        PageAction::IndexNumbers(numbers) => command(
            app,
            if numbers {
                tray::CMD_RESTAURANT_INDEX_NUMBERS
            } else {
                tray::CMD_RESTAURANT_INDEX_DOTS
            },
        ),
        PageAction::Layout(mode) => command(
            app,
            match mode {
                LunchItemDisplayMode::Classic => tray::CMD_LUNCH_LAYOUT_CLASSIC,
                LunchItemDisplayMode::Standard => tray::CMD_LUNCH_LAYOUT_STANDARD,
                LunchItemDisplayMode::Compact => tray::CMD_LUNCH_LAYOUT_COMPACT,
            },
        ),
        PageAction::HoursAsStatus(on) => {
            app.update_settings(|s| s.hours_as_status = on);
            command(app, tray::CMD_SETTINGS_CHANGED);
        }
        PageAction::ToggleShowPrices => command(app, tray::CMD_TOGGLE_SHOW_PRICES),
        PageAction::ToggleStudentPrice => command(app, tray::CMD_TOGGLE_SHOW_STUDENT_PRICE),
        PageAction::ToggleStaffPrice => command(app, tray::CMD_TOGGLE_SHOW_STAFF_PRICE),
        PageAction::ToggleGuestPrice => command(app, tray::CMD_TOGGLE_SHOW_GUEST_PRICE),
        PageAction::TogglePriceGroupNames => command(app, tray::CMD_TOGGLE_PRICE_GROUP_NAMES),
        PageAction::SetAllergens(show) => {
            if show != settings.show_allergens {
                command(app, tray::CMD_TOGGLE_SHOW_ALLERGENS);
            }
        }
        PageAction::ToggleHighlightG => command(app, tray::CMD_TOGGLE_HIGHLIGHT_G),
        PageAction::ToggleHighlightVeg => command(app, tray::CMD_TOGGLE_HIGHLIGHT_VEG),
        PageAction::ToggleHighlightL => command(app, tray::CMD_TOGGLE_HIGHLIGHT_L),
        PageAction::RemoveSnippet(value, ingredient) => {
            let _ = crate::favorites::remove_snippet(&value, ingredient);
            popup::favorites_changed();
            command(app, tray::CMD_SETTINGS_CHANGED);
        }
        PageAction::AddIngredient(value) => {
            let _ = crate::favorites::add_snippet(&value, true);
            popup::favorites_changed();
            command(app, tray::CMD_SETTINGS_CHANGED);
        }
        PageAction::ToggleRestaurant(code) => {
            app.update_settings(|s| crate::restaurant::toggle_hidden(s, &code));
            command(app, tray::CMD_SETTINGS_CHANGED);
        }
        PageAction::MoveRestaurant(code, delta) => {
            app.update_settings(|s| crate::restaurant::move_restaurant(s, &code, delta));
            command(app, tray::CMD_SETTINGS_CHANGED);
        }
        PageAction::Prices(choice) => {
            app.update_settings(|s| choice.apply(s));
            command(app, tray::CMD_SETTINGS_CHANGED);
        }
        PageAction::CheckForUpdates => command(app, tray::CMD_CHECK_FOR_UPDATES),
        PageAction::SendFeedback => command(app, tray::CMD_SUBMIT_FEEDBACK),
        PageAction::OpenDataFolder => command(app, tray::CMD_OPEN_APPDATA_DIR),
        PageAction::ToggleLogging => command(app, tray::CMD_TOGGLE_LOGGING),
        // Handled above.
        PageAction::StartInput(_) => {}
        PageAction::Tab(tab) => {
            PAGE.with(|p| {
                if let Some(s) = p.borrow_mut().as_mut() {
                    s.step = tab.min(popup::SETTINGS_TABS - 1);
                }
            });
            reset_scroll = true;
        }
        PageAction::Back | PageAction::Next => {
            PAGE.with(|p| {
                if let Some(s) = p.borrow_mut().as_mut() {
                    s.step = if action == PageAction::Back {
                        s.step.saturating_sub(1)
                    } else {
                        (s.step + 1).min(popup::SETUP_STEPS - 1)
                    };
                }
            });
            reset_scroll = true;
        }
        PageAction::Finish => {
            app.update_settings(|s| s.has_completed_setup = true);
            unsafe {
                let tray_hwnd = app.hwnd_tray();
                let _ = DestroyWindow(hwnd);
                let _ = PostMessageW(tray_hwnd, WM_APP_SHOW_EXISTING, WPARAM(0), LPARAM(0));
            }
            return;
        }
    }
    if reset_scroll {
        PAGE.with(|p| {
            if let Some(s) = p.borrow_mut().as_mut() {
                s.scroll = 0.0;
            }
        });
    }
    unsafe {
        sync_title(hwnd, app);
        apply_chrome(hwnd, app);
        InvalidateRect(hwnd, None, false);
    }
}

fn setup_key(hwnd: HWND, app: &App) {
    let (kind, step) = match PAGE.with(|p| p.borrow().as_ref().map(|s| (s.kind, s.step))) {
        Some(v) => v,
        None => return,
    };
    if kind == PageKind::Setup {
        let action = if step + 1 >= popup::SETUP_STEPS {
            PageAction::Finish
        } else {
            PageAction::Next
        };
        apply(hwnd, app, action);
    }
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || {
        (
            (lparam.0 as u32 & 0xFFFF) as i16 as i32,
            ((lparam.0 as u32 >> 16) & 0xFFFF) as i16 as i32,
        )
    };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            let before = PAGE.with(|p| p.borrow().as_ref().and_then(|s| s.mouse));
            let old_hit = before.and_then(|(bx, by)| hit_at(bx, by)).map(|(i, _)| i);
            let new_hit = hit_at(x, y).map(|(i, _)| i);
            let start_tracking = PAGE.with(|p| {
                let mut p = p.borrow_mut();
                let Some(s) = p.as_mut() else { return false };
                s.mouse = Some((x, y));
                let start = !s.tracking;
                s.tracking = true;
                start
            });
            if start_tracking {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            if old_hit != new_hit || before.is_none() {
                InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            PAGE.with(|p| {
                if let Some(s) = p.borrow_mut().as_mut() {
                    s.mouse = None;
                    s.tracking = false;
                }
            });
            InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            let hit = hit_at(x, y).map(|(_, a)| a);
            PAGE.with(|p| {
                if let Some(s) = p.borrow_mut().as_mut() {
                    s.down = hit;
                }
            });
            SetCapture(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let (x, y) = point();
            let down = PAGE.with(|p| p.borrow_mut().as_mut().and_then(|s| s.down.take()));
            let up = hit_at(x, y).map(|(_, a)| a);
            if let (Some(down), Some(up)) = (down, up) {
                if down == up {
                    if let Some(app) = app_ptr() {
                        apply(hwnd, &*app, up);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let step = popup::PAGE_SCROLL_STEP * dpi_scale(hwnd);
            scroll_by(hwnd, -delta / 120.0 * step);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let f = dpi_scale(hwnd);
            let page = popup::PAGE_HEIGHT * f * 0.8;
            if input_open() {
                match wparam.0 as u16 {
                    k if k == VK_ESCAPE.0 => {
                        PAGE.with(|p| {
                            if let Some(s) = p.borrow_mut().as_mut() {
                                s.input = None;
                            }
                        });
                        InvalidateRect(hwnd, None, false);
                    }
                    k if k == VK_RETURN.0 => {
                        if let Some(app) = app_ptr() {
                            commit_input(hwnd, &*app);
                        }
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            match wparam.0 as u16 {
                k if k == VK_ESCAPE.0 => {
                    let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                k if k == VK_RETURN.0 => {
                    if let Some(app) = app_ptr() {
                        setup_key(hwnd, &*app);
                    }
                }
                k if k == VK_TAB.0 && GetKeyState(VK_CONTROL.0 as i32) < 0 => {
                    let settings_tab = PAGE.with(|p| {
                        p.borrow()
                            .as_ref()
                            .filter(|s| s.kind == PageKind::Settings)
                            .map(|s| s.step)
                    });
                    if let (Some(tab), Some(app)) = (settings_tab, app_ptr()) {
                        let n = popup::SETTINGS_TABS;
                        let back = GetKeyState(VK_SHIFT.0 as i32) < 0;
                        let next = if back {
                            (tab + n - 1) % n
                        } else {
                            (tab + 1) % n
                        };
                        apply(hwnd, &*app, PageAction::Tab(next));
                    }
                }
                k if k == VK_UP.0 => scroll_by(hwnd, -40.0 * f),
                k if k == VK_DOWN.0 => scroll_by(hwnd, 40.0 * f),
                k if k == VK_PRIOR.0 => scroll_by(hwnd, -page),
                k if k == VK_NEXT.0 => scroll_by(hwnd, page),
                k if k == VK_HOME.0 => scroll_by(hwnd, -1.0e6),
                k if k == VK_END.0 => scroll_by(hwnd, 1.0e6),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CHAR if input_open() => {
            let ch = char::from_u32(wparam.0 as u32);
            PAGE.with(|p| {
                if let Some((_, text)) = p.borrow_mut().as_mut().and_then(|s| s.input.as_mut()) {
                    match ch {
                        Some('\u{8}') => {
                            text.pop();
                        }
                        Some(c) if !c.is_control() && text.chars().count() < 40 => text.push(c),
                        _ => {}
                    }
                }
            });
            InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let r = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            popup::invalidate_system_theme();
            if let Some(app) = app_ptr() {
                apply_chrome(hwnd, &*app);
            }
            InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_CLOSE => {
            // Closing setup counts as having seen it; it is in Settings.
            let setup = PAGE.with(|p| p.borrow().as_ref().map(|s| s.kind)) == Some(PageKind::Setup);
            if let Some(app) = app_ptr() {
                if setup {
                    (*app).update_settings(|s| s.has_completed_setup = true);
                }
            }
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PAGE.with(|p| *p.borrow_mut() = None);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
