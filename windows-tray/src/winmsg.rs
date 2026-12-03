//! Win32 window procedures and message dispatch for the tray and popup windows.
//!
//! This module is the boundary between raw Windows messages and higher-level app,
//! tray, and popup behavior.

use crate::app::{
    App, FetchApplyOutcome, FetchMessage, UpdateCheckMessage, UpdateCheckOutcome, REFRESH_MINUTES,
};
use crate::log::log_line;
use crate::popup;
use crate::restaurant::available_restaurants;
use crate::settings::LunchItemDisplayMode;
use crate::tray;
use crate::util::to_wstring;
use std::mem::size_of;
use std::sync::{Mutex, OnceLock};
use time::{OffsetDateTime, Time};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW, GetWindowRect, KillTimer,
    LoadCursorW, MessageBoxW, PostQuitMessage, RegisterClassExW, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, GWL_STYLE,
    HTCLIENT, IDC_ARROW, IDC_HAND, IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONWARNING,
    MB_YESNO, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, WM_ACTIVATE, WM_APP, WM_COMMAND,
    WM_CONTEXTMENU, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE,
    WM_NCCREATE, WM_NCHITTEST, WM_NCPAINT, WM_PAINT, WM_POWERBROADCAST, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_THEMECHANGED, WM_TIMECHANGE, WM_TIMER, WNDCLASSEXW, WS_CAPTION,
};

pub const TRAY_WND_CLASS: &str = "LunchTrayTrayWindow";
pub const POPUP_WND_CLASS: &str = "LunchTrayPopupWindow";

pub const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
pub const WM_APP_FETCH_COMPLETE: u32 = WM_APP + 2;
pub const WM_APP_SHOW_EXISTING: u32 = WM_APP + 3;
pub const WM_APP_UPDATE_CHECK_COMPLETE: u32 = WM_APP + 4;

pub const TIMER_REFRESH: usize = 1;
pub const TIMER_MIDNIGHT: usize = 2;
pub const TIMER_STALE_CHECK: usize = 3;
pub const TIMER_RETRY_FETCH: usize = 4;
const TRAY_CLOSE_SUPPRESS_OPEN_MS: i64 = 250;
static LAST_POPUP_CLOSE_REQUEST_MS: OnceLock<Mutex<i64>> = OnceLock::new();

/// Registers the hidden tray window class and the popup window class.
pub fn register_window_classes(
    hinstance: windows::Win32::Foundation::HINSTANCE,
) -> anyhow::Result<()> {
    unsafe {
        let tray_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(tray_wndproc),
            hInstance: hinstance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(to_wstring(TRAY_WND_CLASS).as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&tray_class) == 0 {
            return Err(anyhow::anyhow!("RegisterClassExW for tray failed"));
        }

        let popup_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(popup_wndproc),
            hInstance: hinstance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(to_wstring(POPUP_WND_CLASS).as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&popup_class) == 0 {
            return Err(anyhow::anyhow!("RegisterClassExW for popup failed"));
        }
    }
    crate::settings_window::register_class(hinstance)?;
    Ok(())
}

/// Window procedure for the hidden tray message window.
pub unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            LRESULT(1)
        }
        WM_TRAY_CALLBACK => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let event_raw = lparam.0 as u32;
            let event = event_raw & 0xFFFF;
            if event != WM_MOUSEMOVE {
                log_line(&format!(
                    "tray callback event=0x{:04x} raw=0x{:08x}",
                    event, event_raw
                ));
            }
            match event {
                WM_MOUSEMOVE => {}
                WM_LBUTTONUP => {
                    log_line("tray left click");
                    let popup_hwnd = app.hwnd_popup();
                    if popup_is_visible(popup_hwnd) {
                        note_popup_close_request();
                        app.persist_settings();
                        let state = app.snapshot();
                        popup::begin_close_animation(popup_hwnd, &state);
                    } else if popup_close_requested_recently() {
                        log_line("tray left click ignored: popup close in progress/recent");
                    } else {
                        log_line("tray left click open popup");
                        let state = app.snapshot();
                        if let Some(rect) = tray::tray_icon_rect(hwnd) {
                            popup::show_popup_for_tray_icon(popup_hwnd, &state, rect);
                        } else if let Some(cursor_point) = cursor_point() {
                            popup::show_popup_at(popup_hwnd, &state, cursor_point);
                        } else {
                            popup::show_popup(popup_hwnd, &state);
                        }
                        let _ = SetForegroundWindow(popup_hwnd);
                        handle_stale_check(hwnd, app, false);
                    }
                }
                WM_RBUTTONUP => {}
                WM_CONTEXTMENU => {
                    log_line("tray context menu");
                    app.persist_settings();
                    let state = app.snapshot();
                    popup::begin_close_animation(app.hwnd_popup(), &state);
                    tray::show_context_menu(hwnd, &state);
                }
                WM_MBUTTONUP => {
                    log_line("tray middle click");
                    app.open_current_url();
                }
                WM_MOUSEWHEEL => {}
                _ => {}
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => LRESULT(0),
        WM_APP_SHOW_EXISTING => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let popup_hwnd = app.hwnd_popup();
            if popup_is_visible(popup_hwnd) {
                let _ = SetForegroundWindow(popup_hwnd);
            } else {
                let state = app.snapshot();
                if let Some(rect) = tray::tray_icon_rect(hwnd) {
                    popup::show_popup_for_tray_icon(popup_hwnd, &state, rect);
                } else if let Some(cursor_point) = cursor_point() {
                    popup::show_popup_at(popup_hwnd, &state, cursor_point);
                } else {
                    popup::show_popup(popup_hwnd, &state);
                }
                let _ = SetForegroundWindow(popup_hwnd);
                handle_stale_check(hwnd, app, false);
            }
            LRESULT(0)
        }
        // Timers stand still while the PC sleeps, so after a night asleep the
        // midnight rollover has not run and the menu is yesterday's. Waking
        // or a clock change re-aims midnight and fetches today right away.
        WM_POWERBROADCAST | WM_TIMECHANGE => {
            let app = app_from_hwnd(hwnd);
            let resumed = msg == WM_TIMECHANGE
                || matches!(
                    wparam.0 as u32,
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND
                );
            if resumed && !app.is_null() {
                schedule_midnight_timer(hwnd);
                handle_stale_check(hwnd, &*app, true);
            }
            LRESULT(1)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            tray::refresh_tray_icon(hwnd);
            // Light/dark and accent changes arrive here; the Windows 11 theme
            // re-reads them on its next paint.
            popup::invalidate_system_theme();
            LRESULT(0)
        }
        WM_COMMAND => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let cmd = (wparam.0 & 0xffff) as u16;
            handle_command(hwnd, app, cmd);
            LRESULT(0)
        }
        WM_TIMER => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            match wparam.0 {
                TIMER_REFRESH => {
                    app.refresh_current_from_timer();
                }
                TIMER_MIDNIGHT => {
                    app.refresh_current_at_midnight();
                    schedule_midnight_timer(hwnd);
                }
                TIMER_STALE_CHECK => {
                    handle_stale_check(hwnd, app, false);
                }
                TIMER_RETRY_FETCH => {
                    let _ = KillTimer(hwnd, TIMER_RETRY_FETCH);
                    app.start_refresh_retry();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_FETCH_COMPLETE => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let ptr = lparam.0 as *mut FetchMessage;
            if !ptr.is_null() {
                let message = *Box::from_raw(ptr);
                let outcome = app.apply_fetch_message(message);
                match outcome {
                    FetchApplyOutcome::CurrentSuccess => {
                        popup::invalidate_layout_budget_cache();
                        cancel_retry_timer(hwnd);
                        app.prefetch_enabled_restaurants();
                        let state = app.snapshot();
                        if popup_is_visible(app.hwnd_popup()) {
                            popup::resize_popup_keep_position(app.hwnd_popup(), &state);
                        } else {
                            popup::hide_popup(app.hwnd_popup());
                        }
                    }
                    FetchApplyOutcome::CurrentStale => {
                        popup::invalidate_layout_budget_cache();
                        let delay = app.current_retry_delay_ms();
                        schedule_retry_timer(hwnd, delay);
                        app.prefetch_enabled_restaurants();
                        let state = app.snapshot();
                        if popup_is_visible(app.hwnd_popup()) {
                            popup::resize_popup_keep_position(app.hwnd_popup(), &state);
                        }
                    }
                    FetchApplyOutcome::CurrentFailure => {
                        let delay = app.current_retry_delay_ms();
                        schedule_retry_timer(hwnd, delay);
                        let state = app.snapshot();
                        if popup_is_visible(app.hwnd_popup()) {
                            popup::resize_popup_keep_position(app.hwnd_popup(), &state);
                        }
                    }
                    FetchApplyOutcome::BackgroundSuccess => {
                        // A prefetch just rewrote another restaurant's cache
                        // file, which is exactly the input the layout budget is
                        // built from. Without this the budget keeps yesterday's
                        // widths until some setting change happens to rebuild
                        // it, and the popup is sized too narrow for whatever the
                        // prefetch brought in. Deliberately no resize here: the
                        // popup on screen is not the restaurant that changed.
                        popup::invalidate_layout_budget_cache();
                    }
                    FetchApplyOutcome::BackgroundFailure => {}
                }
            }
            LRESULT(0)
        }
        WM_APP_UPDATE_CHECK_COMPLETE => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let ptr = lparam.0 as *mut UpdateCheckMessage;
            if !ptr.is_null() {
                let message = *Box::from_raw(ptr);
                app.finish_update_check();
                handle_update_check_message(hwnd, app, message);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let app = app_from_hwnd(hwnd);
            if !app.is_null() {
                let app_ref = &*(app);
                app_ref.persist_settings();
                crate::settings_window::close();
                tray::remove_tray_icon(hwnd);
                let _ = DestroyWindow(app_ref.hwnd_popup());
                drop(Box::from_raw(app));
            }
            cancel_retry_timer(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Window procedure for the visible popup window.
/// True for the tray popup, false for the captioned window `--no-tray` creates.
unsafe fn popup_is_frameless(hwnd: HWND) -> bool {
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
    style & WS_CAPTION.0 == 0
}

pub unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            LRESULT(1)
        }
        WM_PAINT => {
            let app = app_from_hwnd(hwnd);
            if !app.is_null() {
                let app = &*(app);
                let state = app.snapshot();
                popup::paint_popup(hwnd, &state);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // The popup carries WS_THICKFRAME only so DWM gives it a real window
        // shadow. Claiming the whole window rect as client area keeps the frame
        // itself invisible, and reporting every hit as client suppresses the
        // resize edges that style would otherwise put around the popup. Skipped
        // in `--no-tray` mode, where the popup is a normal captioned window and
        // both overrides would strip its title bar. Both forms of the message
        // (wParam TRUE and FALSE) are answered: letting the FALSE form through
        // gave the popup back a classic grey sizing frame now and then.
        WM_NCCALCSIZE if popup_is_frameless(hwnd) => LRESULT(0),
        WM_NCHITTEST if popup_is_frameless(hwnd) => LRESULT(HTCLIENT as isize),
        // Nothing of the frame is ever painted. Left to itself, Windows draws
        // the classic grey sizing frame over the popup's edge when the popup
        // loses focus (a double-click that closes it, say): through
        // WM_NCACTIVATE, WM_NCPAINT, and uxtheme's undocumented
        // WM_NCUAHDRAWCAPTION (0xAE) and WM_NCUAHDRAWFRAME (0xAF). An lParam
        // of -1 lets WM_NCACTIVATE do its bookkeeping without the repaint.
        WM_NCACTIVATE if popup_is_frameless(hwnd) => DefWindowProcW(hwnd, msg, wparam, LPARAM(-1)),
        WM_NCPAINT if popup_is_frameless(hwnd) => LRESULT(0),
        0x00AE | 0x00AF if popup_is_frameless(hwnd) => LRESULT(0),
        WM_DPICHANGED => {
            let app = app_from_hwnd(hwnd);
            if !app.is_null() {
                let app = &*(app);
                let dpi_x = (wparam.0 & 0xFFFF) as u16;
                let dpi_y = ((wparam.0 >> 16) & 0xFFFF) as u16;
                log_line(&format!("popup dpi changed: {}x{}", dpi_x, dpi_y));
                if popup_is_visible(hwnd) {
                    let state = app.snapshot();
                    popup::resize_popup_keep_position(hwnd, &state);
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let app = app_from_hwnd(hwnd);
            if wparam.0 == 0 {
                popup::cancel_text_selection(hwnd);
                note_popup_close_request();
                if !app.is_null() {
                    let app = &*(app);
                    app.persist_settings();
                    let state = app.snapshot();
                    popup::begin_close_animation(hwnd, &state);
                } else {
                    popup::hide_popup(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let x = (lparam.0 as u32 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 as u32 >> 16) & 0xFFFF) as i16 as i32;
            let settings = app.settings_snapshot();
            let hovered_header = popup::header_button_at(hwnd, &settings, x, y);
            if hovered_header.is_some() {
                if popup::update_hovered_header_button(hwnd, hovered_header) {
                    popup::request_repaint(hwnd);
                }
                apply_popup_cursor(hwnd, &settings, x, y);
                return LRESULT(0);
            }
            if popup::header_marker_index_at(hwnd, &settings, x, y).is_some() {
                apply_popup_cursor(hwnd, &settings, x, y);
                return LRESULT(0);
            }
            if popup::toggle_recipe_info_at(hwnd, x, y) {
                return LRESULT(0);
            }
            if popup::begin_text_selection(hwnd, x, y) {
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let key = wparam.0 as u32;
            #[cfg(feature = "perf-counters")]
            if key == 0x7A {
                crate::perf::reset();
                log_line("popup performance counters reset");
                return LRESULT(0);
            }
            #[cfg(feature = "perf-counters")]
            if key == 0x7B {
                match crate::perf::append_report(crate::perf::current_gdi_batch_limit()) {
                    Ok(path) => log_line(&format!(
                        "popup performance counters written to {}",
                        path.display()
                    )),
                    Err(error) => log_line(&format!(
                        "failed to write popup performance counters: {error}"
                    )),
                }
                return LRESULT(0);
            }
            crate::perf::count_key_down();
            match key {
                0x1B => {
                    popup::cancel_text_selection(hwnd);
                    app.persist_settings();
                    let state = app.snapshot();
                    popup::begin_close_animation(hwnd, &state);
                }
                0x26 | 0x28 => {
                    let notches = if key == 0x26 { 1.0 } else { -1.0 };
                    popup::scroll_menu(hwnd, notches);
                }
                0x25 | 0x41 => {
                    if !keydown_is_repeat(lparam) {
                        cycle_popup_restaurant(hwnd, app, -1);
                    }
                }
                0x27 | 0x44 => {
                    if !keydown_is_repeat(lparam) {
                        cycle_popup_restaurant(hwnd, app, 1);
                    }
                }
                _ => {
                    if !keydown_is_repeat(lparam) {
                        if let Some(index) = popup_shortcut_index(key) {
                            select_popup_restaurant_index(hwnd, app, index);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let _mouse_move_guard = crate::perf::begin_mouse_move();
            let x = (lparam.0 as u32 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 as u32 >> 16) & 0xFFFF) as i16 as i32;
            track_popup_mouse_leave(hwnd);
            popup::update_text_selection(hwnd, x, y);
            let app = app_from_hwnd(hwnd);
            if !app.is_null() {
                let app = &*(app);
                let settings = app.settings_snapshot();
                let hovered_header = popup::header_button_at(hwnd, &settings, x, y);
                if popup::update_hovered_header_button(hwnd, hovered_header) {
                    popup::request_repaint(hwnd);
                }
                apply_popup_cursor(hwnd, &settings, x, y);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if popup::update_hovered_header_button(hwnd, None) {
                popup::request_repaint(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let x = (lparam.0 as u32 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 as u32 >> 16) & 0xFFFF) as i16 as i32;
            if popup::text_selection_active(hwnd) {
                if popup::finish_text_selection(hwnd, x, y) {
                    let state = app.snapshot();
                    popup::resize_popup_keep_position(hwnd, &state);
                }
                return LRESULT(0);
            }
            let settings = app.settings_snapshot();
            if let Some(action) = popup::header_button_at(hwnd, &settings, x, y) {
                match action {
                    popup::HeaderButtonAction::Prev => {
                        cycle_popup_restaurant(hwnd, app, -1);
                        let settings = app.settings_snapshot();
                        let hovered_header = popup::header_button_at(hwnd, &settings, x, y);
                        let _ = popup::update_hovered_header_button(hwnd, hovered_header);
                        apply_popup_cursor(hwnd, &settings, x, y);
                    }
                    popup::HeaderButtonAction::Next => {
                        cycle_popup_restaurant(hwnd, app, 1);
                        let settings = app.settings_snapshot();
                        let hovered_header = popup::header_button_at(hwnd, &settings, x, y);
                        let _ = popup::update_hovered_header_button(hwnd, hovered_header);
                        apply_popup_cursor(hwnd, &settings, x, y);
                    }
                    popup::HeaderButtonAction::Close => {
                        app.persist_settings();
                        let state = app.snapshot();
                        popup::begin_close_animation(hwnd, &state);
                        return LRESULT(0);
                    }
                    popup::HeaderButtonAction::Refresh => {
                        app.refresh_current_manually();
                        popup::request_repaint(hwnd);
                    }
                    popup::HeaderButtonAction::Website => {
                        app.open_restaurant_page();
                    }
                    popup::HeaderButtonAction::Settings => {
                        app.persist_settings();
                        let state = app.snapshot();
                        popup::begin_close_animation(hwnd, &state);
                        crate::settings_window::open(app, popup::PageKind::Settings);
                        return LRESULT(0);
                    }
                }
            } else if let Some(index) = popup::header_marker_index_at(hwnd, &settings, x, y) {
                select_popup_restaurant_index(hwnd, app, index);
                let settings = app.settings_snapshot();
                apply_popup_cursor(hwnd, &settings, x, y);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            popup::cancel_text_selection(hwnd);
            let app = app_from_hwnd(hwnd);
            if !app.is_null() {
                let app = &*(app);
                app.persist_settings();
                let state = app.snapshot();
                popup::begin_close_animation(hwnd, &state);
                let state = app.snapshot();
                tray::show_context_menu(app.hwnd_tray(), &state);
            }
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let x = (lparam.0 as u32 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 as u32 >> 16) & 0xFFFF) as i16 as i32;
            popup::cancel_text_selection(hwnd);
            if popup::collapse_recipe_detail_at(hwnd, x, y) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(hwnd, &state);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            crate::perf::count_mouse_wheel();
            let app = app_from_hwnd(hwnd);
            if app.is_null() {
                return LRESULT(0);
            }
            let app = &*(app);
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut point = POINT {
                x: (lparam.0 as u32 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 as u32 >> 16) & 0xFFFF) as i16 as i32,
            };
            let mut window_rect = RECT::default();
            if GetWindowRect(hwnd, &mut window_rect).is_ok() {
                point.x -= window_rect.left;
                point.y -= window_rect.top;
            }
            if popup::scroll_recipe_detail_at(hwnd, point.x, point.y, delta) {
                return LRESULT(0);
            }
            // The Windows 11 panel has a fixed size, so as on the mac the
            // wheel scrolls the menu; the header buttons switch restaurants.
            if popup::menu_scrolls(&app.snapshot().settings) {
                popup::scroll_menu(hwnd, delta as f32 / 120.0);
                return LRESULT(0);
            }
            if delta > 0 {
                cycle_popup_restaurant(hwnd, app, -1);
            } else if delta < 0 {
                cycle_popup_restaurant(hwnd, app, 1);
            } else {
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == popup::POPUP_ANIM_TIMER_ID {
                crate::perf::count_animation_tick();
                popup::tick_animation(hwnd);
                return LRESULT(0);
            }
            if wparam.0 == popup::POPUP_HEADER_PRESS_TIMER_ID {
                popup::tick_header_button_press(hwnd);
                return LRESULT(0);
            }
            if wparam.0 == popup::POPUP_HOURS_PEEK_TIMER_ID {
                popup::end_hours_peek(hwnd);
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            popup::release_back_buffer();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_popup_cursor(hwnd: HWND, settings: &crate::settings::Settings, x: i32, y: i32) {
    let cursor_id = match popup::cursor_kind_at(hwnd, settings, x, y) {
        popup::PopupCursorKind::Hand => IDC_HAND,
        popup::PopupCursorKind::Arrow => IDC_ARROW,
    };
    unsafe {
        let _ = SetCursor(LoadCursorW(None, cursor_id).unwrap_or_default());
    }
}

fn cycle_popup_restaurant(hwnd: HWND, app: &App, direction: i32) {
    let old_state = app.snapshot();
    popup::press_navigation_button(hwnd, direction);
    popup::clear_interaction_state(hwnd);
    app.cycle_restaurant(direction);
    crate::perf::count_restaurant_switch();
    let _ = app.load_cache_for_current();
    app.maybe_refresh_on_selection();
    let new_state = app.snapshot();
    popup::resize_popup_keep_position(hwnd, &new_state);
    popup::begin_switch_animation(hwnd, &old_state, &new_state, direction);
}

fn popup_shortcut_index(key: u32) -> Option<usize> {
    match key {
        0x31..=0x39 => Some((key - 0x31) as usize),
        0x30 => Some(9),
        0x61..=0x69 => Some((key - 0x61) as usize),
        0x60 => Some(9),
        _ => None,
    }
}

fn keydown_is_repeat(lparam: LPARAM) -> bool {
    (lparam.0 as u64 & (1 << 30)) != 0
}

fn select_popup_restaurant_index(hwnd: HWND, app: &App, index: usize) {
    let old_state = app.snapshot();
    let restaurants = available_restaurants(&old_state.settings);
    let old_index = restaurants
        .iter()
        .position(|restaurant| restaurant.code == old_state.settings.restaurant_code)
        .unwrap_or(0);

    if !app.set_restaurant_index(index) {
        return;
    }

    popup::clear_interaction_state(hwnd);
    let _ = app.load_cache_for_current();
    app.maybe_refresh_on_selection();

    let new_state = app.snapshot();
    let new_index = restaurants
        .iter()
        .position(|restaurant| restaurant.code == new_state.settings.restaurant_code)
        .unwrap_or(index);
    if new_index == old_index {
        popup::resize_popup_keep_position(hwnd, &new_state);
        return;
    }

    crate::perf::count_restaurant_switch();
    let direction = if new_index > old_index { 1 } else { -1 };
    popup::resize_popup_keep_position(hwnd, &new_state);
    popup::begin_switch_animation(hwnd, &old_state, &new_state, direction);
}

fn handle_command(hwnd: HWND, app: &App, cmd: u16) {
    match cmd {
        tray::CMD_OPEN_POPUP => unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                hwnd,
                WM_APP_SHOW_EXISTING,
                WPARAM(0),
                LPARAM(0),
            );
        },
        tray::CMD_OPEN_SETTINGS => {
            crate::settings_window::open(app, popup::PageKind::Settings);
        }
        tray::CMD_SETTINGS_CHANGED => {
            if app.reconcile_restaurants() {
                let _ = app.load_cache_for_current();
                app.maybe_refresh_on_selection();
            }
            popup::invalidate_layout_budget_cache();
        }
        tray::CMD_LANGUAGE_FI => {
            app.set_language("fi");
            let _ = app.load_cache_for_current();
            app.maybe_refresh_on_language_switch();
        }
        tray::CMD_LANGUAGE_EN => {
            app.set_language("en");
            let _ = app.load_cache_for_current();
            app.maybe_refresh_on_language_switch();
        }
        tray::CMD_TOGGLE_SHOW_PRICES => {
            app.toggle_show_prices();
        }
        tray::CMD_TOGGLE_SHOW_ALLERGENS => {
            app.toggle_show_allergens();
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_TOGGLE_HIGHLIGHT_G => {
            app.toggle_highlight_gluten_free();
        }
        tray::CMD_TOGGLE_HIGHLIGHT_VEG => {
            app.toggle_highlight_veg();
        }
        tray::CMD_TOGGLE_HIGHLIGHT_L => {
            app.toggle_highlight_lactose_free();
        }
        tray::CMD_TOGGLE_SHOW_STUDENT_PRICE => {
            app.toggle_show_student_price();
        }
        tray::CMD_TOGGLE_SHOW_STAFF_PRICE => {
            app.toggle_show_staff_price();
        }
        tray::CMD_TOGGLE_SHOW_GUEST_PRICE => {
            app.toggle_show_guest_price();
        }
        tray::CMD_TOGGLE_PRICE_GROUP_NAMES => {
            app.toggle_show_price_group_names();
        }
        tray::CMD_LUNCH_LAYOUT_CLASSIC => {
            app.set_lunch_item_display_mode(LunchItemDisplayMode::Classic);
            popup::invalidate_layout_budget_cache();
        }
        tray::CMD_LUNCH_LAYOUT_STANDARD => {
            app.set_lunch_item_display_mode(LunchItemDisplayMode::Standard);
            popup::invalidate_layout_budget_cache();
        }
        tray::CMD_LUNCH_LAYOUT_COMPACT => {
            app.set_lunch_item_display_mode(LunchItemDisplayMode::Compact);
            popup::invalidate_layout_budget_cache();
        }
        tray::CMD_THEME_LIGHT => {
            app.set_theme("light");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_DARK => {
            app.set_theme("dark");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_GRANDPA => {
            app.set_theme("grandpa");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_GRANDMA => {
            app.set_theme("grandma");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_BLUE => {
            app.set_theme("blue");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_GREEN => {
            app.set_theme("green");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_AMBER => {
            app.set_theme("amber");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_TELETEXT1 => {
            app.set_theme("teletext1");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_WINDOWS11 => {
            app.set_theme("windows11");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_THEME_TELETEXT2 => {
            app.set_theme("teletext2");
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        cmd if cmd >= tray::CMD_CUSTOM_THEME_BASE && cmd <= tray::CMD_CUSTOM_THEME_LAST => {
            let index = (cmd - tray::CMD_CUSTOM_THEME_BASE) as usize;
            let themes = crate::custom_themes::custom_themes();
            if let Some(theme) = themes.get(index) {
                app.set_theme(&theme.name);
                if popup_is_visible(app.hwnd_popup()) {
                    let state = app.snapshot();
                    popup::resize_popup_keep_position(app.hwnd_popup(), &state);
                }
            }
        }
        tray::CMD_WIDGET_SCALE_SMALL => {
            app.set_widget_scale("small");
        }
        tray::CMD_WIDGET_SCALE_NORMAL => {
            app.set_widget_scale("normal");
        }
        tray::CMD_WIDGET_SCALE_LARGE => {
            app.set_widget_scale("large");
        }
        tray::CMD_TOGGLE_ANIMATIONS => {
            app.toggle_animations();
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_RESTAURANT_INDEX_DOTS => {
            app.set_restaurant_index_numbers(false);
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_RESTAURANT_INDEX_NUMBERS => {
            app.set_restaurant_index_numbers(true);
            if popup_is_visible(app.hwnd_popup()) {
                let state = app.snapshot();
                popup::resize_popup_keep_position(app.hwnd_popup(), &state);
            }
        }
        tray::CMD_TOGGLE_STARTUP => {
            let enable = !crate::startup::is_enabled();
            if let Err(err) = crate::startup::set_enabled(enable) {
                log_line(&format!("startup toggle failed: {}", err));
            }
        }
        tray::CMD_TOGGLE_LOGGING => {
            let is_enabled = app.snapshot().settings.enable_logging;
            if !is_enabled && !confirm_enable_logging(hwnd) {
                return;
            }
            app.toggle_logging();
        }
        tray::CMD_OPEN_APPDATA_DIR => {
            app.open_appdata_dir();
        }
        tray::CMD_REFRESH_NOW => {
            app.refresh_current_manually();
        }
        tray::CMD_SUBMIT_FEEDBACK => {
            app.open_feedback_url();
        }
        tray::CMD_CHECK_FOR_UPDATES => {
            let _ = app.start_update_check();
        }
        tray::CMD_QUIT => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        _ => {}
    }
    if popup_is_visible(app.hwnd_popup()) {
        let state = app.snapshot();
        popup::resize_popup_keep_position(app.hwnd_popup(), &state);
    }
}

fn handle_update_check_message(hwnd: HWND, app: &App, message: UpdateCheckMessage) {
    match message.outcome {
        UpdateCheckOutcome::LatestPublished {
            current_version,
            release_url,
        } => match show_update_action_dialog(
            hwnd,
            "Check for updates",
            "You are on the latest published version",
            &format!("Installed version: {}", current_version),
            "Open this release page?",
        ) {
            Ok(true) => app.open_release_url(&release_url),
            Ok(false) => {}
            Err(err) => log_line(&format!("update dialog failed: {}", err)),
        },
        UpdateCheckOutcome::UpdateAvailable {
            current_version,
            latest_version,
            release_url,
        } => match show_update_action_dialog(
            hwnd,
            "Check for updates",
            "New update available",
            &format!(
                "Current version: {}\nLatest version: {}",
                current_version, latest_version
            ),
            "Open GitHub Releases?",
        ) {
            Ok(true) => app.open_release_url(&release_url),
            Ok(false) => {}
            Err(err) => log_line(&format!("update dialog failed: {}", err)),
        },
        UpdateCheckOutcome::NewerThanLatestPublished {
            current_version,
            latest_version,
            releases_url,
        } => match show_update_action_dialog(
            hwnd,
            "Check for updates",
            "You are running a version newer than the latest published release",
            &format!(
                "Installed version: {}\nLatest published version: {}",
                current_version, latest_version
            ),
            "Open GitHub Releases?",
        ) {
            Ok(true) => app.open_release_url(&releases_url),
            Ok(false) => {}
            Err(err) => log_line(&format!("update dialog failed: {}", err)),
        },
        UpdateCheckOutcome::Failed { message } => {
            if let Err(err) = show_update_error_dialog(hwnd, &message) {
                log_line(&format!("update error dialog failed: {}", err));
            }
        }
    }
}

fn show_update_error_dialog(hwnd: HWND, message: &str) -> anyhow::Result<()> {
    let title = to_wstring("Check for updates");
    let content = to_wstring(&format!("Could not check for updates\n\n{}", message));
    unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(content.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_ICONWARNING,
        );
    }
    Ok(())
}

fn show_update_action_dialog(
    hwnd: HWND,
    title: &str,
    instruction: &str,
    content: &str,
    fallback_prompt: &str,
) -> anyhow::Result<bool> {
    let title = to_wstring(title);
    let message = to_wstring(&format!(
        "{}\n\n{}\n\n{}",
        instruction, content, fallback_prompt
    ));
    unsafe {
        Ok(MessageBoxW(
            hwnd,
            PCWSTR(message.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONINFORMATION,
        ) == IDYES)
    }
}

fn confirm_enable_logging(hwnd: HWND) -> bool {
    let title = to_wstring("Enable logging?");
    let message = to_wstring(
        "Diagnostic logging writes app activity to a file in the App Data folder.\n\
The file can grow over time while logging is enabled.\n\n\
Do you want to enable logging now?",
    );
    unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(message.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
}

/// Schedules the recurring refresh, midnight rollover, and stale-date timers.
pub fn schedule_timers(hwnd: HWND) {
    unsafe {
        let _ = SetTimer(hwnd, TIMER_REFRESH, REFRESH_MINUTES * 60 * 1000, None);
    }
    schedule_midnight_timer(hwnd);
    schedule_stale_timer(hwnd);
}

fn schedule_midnight_timer(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(hwnd, TIMER_MIDNIGHT);
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let date = now.date();
        let next_date = date.next_day().unwrap_or(date);
        let next_midnight = OffsetDateTime::new_in_offset(next_date, Time::MIDNIGHT, now.offset());
        let duration = next_midnight - now;
        let millis = duration.whole_milliseconds().max(1000) as u32;
        let _ = SetTimer(hwnd, TIMER_MIDNIGHT, millis, None);
    }
}

fn schedule_stale_timer(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(hwnd, TIMER_STALE_CHECK);
        let interval = 4 * 60 * 60 * 1000;
        let _ = SetTimer(hwnd, TIMER_STALE_CHECK, interval, None);
    }
}

fn schedule_retry_timer(hwnd: HWND, delay_ms: u32) {
    unsafe {
        let _ = KillTimer(hwnd, TIMER_RETRY_FETCH);
        let _ = SetTimer(hwnd, TIMER_RETRY_FETCH, delay_ms.max(1000), None);
    }
    log_line(&format!("scheduled retry in {} ms", delay_ms.max(1000)));
}

fn cancel_retry_timer(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(hwnd, TIMER_RETRY_FETCH);
    }
}

fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn note_popup_close_request() {
    let store = LAST_POPUP_CLOSE_REQUEST_MS.get_or_init(|| Mutex::new(0));
    if let Ok(mut guard) = store.lock() {
        *guard = now_epoch_ms();
    }
}

fn popup_close_requested_recently() -> bool {
    let store = LAST_POPUP_CLOSE_REQUEST_MS.get_or_init(|| Mutex::new(0));
    let now = now_epoch_ms();
    match store.lock() {
        Ok(guard) => now.saturating_sub(*guard) <= TRAY_CLOSE_SUPPRESS_OPEN_MS,
        Err(_) => false,
    }
}

fn popup_is_visible(hwnd: HWND) -> bool {
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool() }
}

fn track_popup_mouse_leave(hwnd: HWND) {
    let mut event = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut event);
    }
}

fn app_from_hwnd(hwnd: HWND) -> *mut App {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App }
}

fn handle_stale_check(hwnd: HWND, app: &App, bypass_cooldown: bool) {
    app.check_stale_date_and_refresh(bypass_cooldown);
    if popup_is_visible(app.hwnd_popup()) {
        let state = app.snapshot();
        popup::resize_popup_keep_position(app.hwnd_popup(), &state);
    }
    let _ = hwnd;
}

fn cursor_point() -> Option<POINT> {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        Some(pt)
    } else {
        None
    }
}
