//! The Windows 11 theme.
//!
//! Unlike the other themes, which each quote a fixed referent, this one has no
//! colours of its own: it follows the system. Light or dark comes from the
//! "app mode" setting, the accent from the user's accent palette, and every
//! surface and text role from the WinUI 3 flyout tokens that the taskbar's own
//! flyouts (clock, volume, network) are drawn with. The aim is for the popup to
//! be indistinguishable from those, so values here are WinUI's, not Fluent
//! web's: the web tokens in `docs/fluent2-reference.md` share the type ramp,
//! spacing and radii but not the surfaces.
//!
//! WinUI defines most fills as translucent black or white over the surface.
//! GDI has no alpha, so each one is composited here against the solid flyout
//! fallback colour once, at palette time.
//!
//! `windows11` follows the system. `windows11-light` and `windows11-dark` force
//! a mode, for snapshots and for anyone who wants the popup fixed.

use super::theme::{ensure_min_contrast, lerp_color, rgb, RecipeDetailPalette, ThemePalette};
use super::*;
use std::cell::Cell;

pub(super) const SYSTEM: &str = "windows11";
pub(super) const LIGHT: &str = "windows11-light";
pub(super) const DARK: &str = "windows11-dark";

pub(super) fn is_windows11(theme: &str) -> bool {
    matches!(theme, SYSTEM | LIGHT | DARK)
}

/// The resolved mode for a Windows 11 theme key.
pub(super) fn is_dark(theme: &str) -> bool {
    match theme {
        LIGHT => false,
        DARK => true,
        _ => system_state().dark,
    }
}

/// The seven-step accent ramp Windows derives from the user's accent colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AccentRamp {
    pub(super) light3: COLORREF,
    pub(super) light2: COLORREF,
    pub(super) light1: COLORREF,
    pub(super) base: COLORREF,
    pub(super) dark1: COLORREF,
    pub(super) dark2: COLORREF,
    pub(super) dark3: COLORREF,
}

/// Windows 11's default blue, used when the registry has no palette.
const DEFAULT_ACCENT: AccentRamp = AccentRamp {
    light3: COLORREF(0x00FF_EB99),
    light2: COLORREF(0x00FF_C24C),
    light1: COLORREF(0x00F8_9100),
    base: COLORREF(0x00D4_7800),
    dark1: COLORREF(0x00C0_6700),
    dark2: COLORREF(0x0092_3E00),
    dark3: COLORREF(0x0068_1A00),
};

#[derive(Debug, Clone, Copy)]
struct SystemState {
    dark: bool,
    accent: AccentRamp,
}

thread_local! {
    /// Read once and kept: the palette is resolved on every paint, and the
    /// registry is the slowest thing that would otherwise be on that path.
    /// Cleared by `invalidate_system_state` on `WM_SETTINGCHANGE`.
    static SYSTEM_STATE: Cell<Option<SystemState>> = const { Cell::new(None) };
}

fn system_state() -> SystemState {
    SYSTEM_STATE.with(|slot| {
        if let Some(state) = slot.get() {
            return state;
        }
        let state = SystemState {
            dark: !read_apps_use_light_theme().unwrap_or(true),
            accent: read_accent_ramp().unwrap_or(DEFAULT_ACCENT),
        };
        slot.set(Some(state));
        state
    })
}

/// Swaps this PC's accent for the Windows default, for `--render-png` shots
/// that should not carry anyone's personal colour.
pub fn use_stock_accent() {
    let dark = system_state().dark;
    SYSTEM_STATE.with(|slot| {
        slot.set(Some(SystemState {
            dark,
            accent: DEFAULT_ACCENT,
        }))
    });
}

/// Forgets the cached app mode and accent so the next paint re-reads them.
pub(super) fn invalidate_system_state() {
    SYSTEM_STATE.with(|slot| slot.set(None));
}

fn read_apps_use_light_theme() -> Option<bool> {
    let mut value = [0u8; 4];
    let len = read_hkcu_value(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        "AppsUseLightTheme",
        &mut value,
    )?;
    (len == 4).then(|| u32::from_le_bytes(value) != 0)
}

/// `AccentPalette` is eight RGBA quads: light 3..1, the accent, dark 1..3, and
/// an unused eighth.
fn read_accent_ramp() -> Option<AccentRamp> {
    let mut value = [0u8; 32];
    let len = read_hkcu_value(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent",
        "AccentPalette",
        &mut value,
    )?;
    if len < 28 {
        return None;
    }
    let at = |i: usize| rgb(value[i * 4], value[i * 4 + 1], value[i * 4 + 2]);
    Some(AccentRamp {
        light3: at(0),
        light2: at(1),
        light1: at(2),
        base: at(3),
        dark1: at(4),
        dark2: at(5),
        dark3: at(6),
    })
}

fn read_hkcu_value(key: &str, name: &str, out: &mut [u8]) -> Option<usize> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_ANY};
    let key = to_wstring(key);
    let name = to_wstring(name);
    let mut len = out.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_ANY,
            None,
            Some(out.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    status.is_ok().then_some(len as usize)
}

/// WinUI's tokens for one mode, already composited onto the flyout surface.
#[derive(Debug, Clone, Copy)]
pub(super) struct Tokens {
    /// `AcrylicBackgroundFillColorDefault`'s solid fallback: the flyout itself.
    pub(super) surface: COLORREF,
    pub(super) text_primary: COLORREF,
    pub(super) text_secondary: COLORREF,
    pub(super) text_tertiary: COLORREF,
    /// `AccentTextFillColorPrimary`.
    pub(super) accent_text: COLORREF,
    /// `SubtleFillColorSecondary` and `Tertiary`: a subtle button's hover and press.
    pub(super) subtle_hover: COLORREF,
    pub(super) subtle_pressed: COLORREF,
    pub(super) divider: COLORREF,
    /// `CardBackgroundFillColorDefault` and `CardStrokeColorDefault`.
    pub(super) card: COLORREF,
    pub(super) card_stroke: COLORREF,
    pub(super) selection: COLORREF,
    /// `SystemFillColorCaution`: a menu for another day, a closure notice.
    pub(super) caution: COLORREF,
    /// The accent itself, for fills drawn at low alpha.
    pub(super) accent_fill: COLORREF,
    pub(super) dark: bool,
}

/// Composites a WinUI `#AARRGGBB` black or white fill over `surface`.
fn over(surface: COLORREF, white: bool, alpha: u8) -> COLORREF {
    let ink = if white {
        rgb(255, 255, 255)
    } else {
        rgb(0, 0, 0)
    };
    lerp_color(surface, ink, alpha as f32 / 255.0)
}

/// The flyout's surface. Dark is what Start and Quick Settings show with
/// transparency on (their acrylic over the dark desktop), not the `#2C2C2C`
/// solid fallback, so the popup sits in with them.
pub(super) fn tokens(theme: &str) -> Tokens {
    let dark = is_dark(theme);
    let surface = if dark {
        rgb(0x24, 0x24, 0x24)
    } else {
        rgb(0xF9, 0xF9, 0xF9)
    };
    tokens_on(dark, surface)
}

/// `SolidBackgroundFillColorBase`, Mica's solid look: a window's frame.
pub(super) fn mica(dark: bool) -> COLORREF {
    if dark {
        rgb(0x20, 0x20, 0x20)
    } else {
        rgb(0xF3, 0xF3, 0xF3)
    }
}

/// `LayerFillColorDefault` over Mica: the content area inside the frame.
pub(super) fn layer(dark: bool) -> COLORREF {
    if dark {
        lerp_color(mica(true), rgb(0x3A, 0x3A, 0x3A), 0x4D as f32 / 255.0)
    } else {
        lerp_color(mica(false), rgb(255, 255, 255), 0x80 as f32 / 255.0)
    }
}

/// The tokens composited onto `surface`.
pub(super) fn tokens_on(dark: bool, surface: COLORREF) -> Tokens {
    let accent = system_state().accent;
    if dark {
        Tokens {
            surface,
            text_primary: rgb(255, 255, 255),
            text_secondary: over(surface, true, 0xC5),
            text_tertiary: over(surface, true, 0x87),
            accent_text: ensure_min_contrast(accent.light3, surface, 4.5),
            subtle_hover: over(surface, true, 0x0F),
            subtle_pressed: over(surface, true, 0x0A),
            divider: over(surface, true, 0x15),
            card: over(surface, true, 0x0D),
            card_stroke: over(surface, false, 0x19),
            // Close to Windows' own text selection, which is the accent
            // itself: anything much paler disappears on this surface.
            selection: lerp_color(surface, accent.base, 0.8),
            caution: rgb(0xFC, 0xE1, 0x00),
            accent_fill: accent.light2,
            dark: true,
        }
    } else {
        Tokens {
            surface,
            text_primary: over(surface, false, 0xE4),
            text_secondary: over(surface, false, 0x9E),
            text_tertiary: over(surface, false, 0x72),
            accent_text: ensure_min_contrast(accent.dark2, surface, 4.5),
            subtle_hover: over(surface, false, 0x09),
            subtle_pressed: over(surface, false, 0x06),
            divider: over(surface, false, 0x0F),
            card: rgb(255, 255, 255),
            card_stroke: over(surface, false, 0x0F),
            selection: lerp_color(surface, accent.light2, 0.65),
            caution: rgb(0x9D, 0x5D, 0x00),
            accent_fill: accent.base,
            dark: false,
        }
    }
}

pub(super) fn palette(theme: &str) -> ThemePalette {
    let t = tokens(theme);
    ThemePalette {
        bg_color: t.surface,
        body_text_color: t.text_primary,
        // Fluent ranks headings by weight, not colour; the semibold face does it.
        heading_color: t.text_primary,
        header_title_color: t.text_primary,
        // Secondary, not tertiary: tertiary sits near 3:1 and allergens are
        // small text that has to clear 4.5:1.
        suffix_color: t.text_secondary,
        suffix_highlight_color: t.accent_text,
        favorite_highlight_color: t.accent_text,
        selection_bg_color: t.selection,
        // No header band: a flyout is one surface, and its buttons are subtle,
        // so they sit on that surface until hovered.
        header_bg_color: t.surface,
        button_bg_color: t.surface,
        button_text_color: t.text_primary,
        divider_color: t.divider,
        group_band_color: Some(t.card),
        border_color: t.card_stroke,
    }
}

pub(super) fn recipe_palette(theme: &str) -> RecipeDetailPalette {
    let t = tokens(theme);
    RecipeDetailPalette {
        bg_color: t.card,
        border_color: t.card_stroke,
        label_color: t.text_secondary,
        text_color: t.text_primary,
        ingredient_highlight_color: t.accent_text,
        selection_text_color: t.text_primary,
    }
}

/// Segoe UI Variable is the Windows 11 UI face; Windows 10 lacks it.
pub(super) fn has_segoe_ui_variable() -> bool {
    font_file_exists("SegUIVar.ttf")
}

/// Segoe Fluent Icons on Windows 11, MDL2 Assets on Windows 10. The code
/// points used here are the same in both.
pub(super) fn icon_font_family() -> &'static str {
    if font_file_exists("SegoeIcons.ttf") {
        "Segoe Fluent Icons"
    } else {
        "Segoe MDL2 Assets"
    }
}

fn font_file_exists(file: &str) -> bool {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
    std::path::Path::new(&windir)
        .join("Fonts")
        .join(file)
        .exists()
}

pub(super) const GLYPH_CHEVRON_LEFT: u16 = 0xE76B;
pub(super) const GLYPH_CHEVRON_RIGHT: u16 = 0xE76C;
pub(super) const GLYPH_CLOSE: u16 = 0xE8BB;
pub(super) const GLYPH_CIRCLE_FILL: u16 = 0xEA3B;
pub(super) const GLYPH_REFRESH: u16 = 0xE72C;
pub(super) const GLYPH_OPEN_IN_NEW: u16 = 0xE8A7;
pub(super) const GLYPH_SETTINGS: u16 = 0xE713;
pub(super) const GLYPH_INFO: u16 = 0xE946;
pub(super) const GLYPH_INFO_FILL: u16 = 0xF167;
pub(super) const GLYPH_STAR_FILL: u16 = 0xE735;
pub(super) const GLYPH_CALENDAR: u16 = 0xE787;
/// "EatDrink": a knife and fork.
pub(super) const GLYPH_DINING: u16 = 0xED56;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::theme::contrast_ratio;

    #[test]
    fn forced_modes_ignore_the_system() {
        assert!(!is_dark(LIGHT));
        assert!(is_dark(DARK));
    }

    #[test]
    fn composited_tokens_match_winui_on_the_flyout_surface() {
        let light = tokens(LIGHT);
        assert_eq!(light.text_primary, rgb(0x1A, 0x1A, 0x1A));
        assert_eq!(light.divider, rgb(0xEA, 0xEA, 0xEA));
        let dark = tokens(DARK);
        // White at 0x15 over the #242424 the shell's flyouts show.
        assert_eq!(dark.divider, rgb(0x36, 0x36, 0x36));
    }

    #[test]
    fn text_roles_clear_body_contrast_in_both_modes() {
        for theme in [LIGHT, DARK] {
            let t = tokens(theme);
            for (name, fg) in [
                ("primary", t.text_primary),
                ("secondary", t.text_secondary),
                ("accent", t.accent_text),
            ] {
                let ratio = contrast_ratio(fg, t.surface);
                assert!(ratio >= 4.5, "{theme} {name} at {ratio:.2}:1");
            }
        }
    }
}
