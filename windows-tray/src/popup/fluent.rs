//! Direct2D + DirectWrite renderer for the Windows 11 theme.
//!
//! The GDI renderer is built around one font at a few sizes, pixel geometry
//! and no alpha, which is right for the retro themes and is exactly what keeps
//! a Fluent popup from looking native. This module draws the whole popup for
//! the Windows 11 theme instead.
//!
//! The layout follows the mac app's panel (`macos/CompassLunch`), which is
//! the design reference: a fixed-size panel that scrolls, a header with the
//! restaurant name over an "n / N" counter and a row of icon buttons, the
//! date line with the opening hours on the right, then each group as its
//! price, its dishes (mains a step heavier, sides lighter and indented, diets
//! on a small line under the name) and its category. The type ramp is the
//! mac app's, which is also Fluent's at these sizes.
//!
//! It consumes the same `Line` model as the GDI path, so animation state and
//! the rest of the popup do not care which renderer drew a frame. Text
//! selection keeps working because the layout pass reports item rows and
//! per-character boundaries from DirectWrite hit-testing in the shape
//! `interaction.rs` already consumes.
//!
//! Rendering uses a *software* DC render target bound to the existing back
//! buffer. A hardware target would load a Direct3D device for a popup this
//! small, which costs far more memory than it saves time.

use super::animation::{current_animation_frame, hovered_header_button, pressed_header_button};
use super::content::{build_lines, current_favorites_snapshot, helsinki_today};
use super::interaction::{
    clear_selection_layout, current_selection_range, expanded_recipe_key, ingredients_in_full,
    store_selection_layout,
};
use super::layout::{
    header_marker_rects, header_rail_top, header_title, header_title_y, popup_scale_for_dpi,
};
use super::render::favorite_match_ranges;
use super::win11::{self, Tokens};
use super::*;
use crate::settings::LunchItemDisplayMode;
use std::cell::RefCell;
use time::Date;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
    IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_HIT_TEST_METRICS, DWRITE_LINE_METRICS, DWRITE_LINE_SPACING_METHOD_UNIFORM,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_TRIMMING_GRANULARITY_WORD,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

// ---------------------------------------------------------------------------
// Type ramp and spacing, in design units (px at 100%), from the mac app's
// `LunchTrayFont` and `MenuPopoverView`.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    Text,
    Display,
    Icons,
    /// The retro looks' editor font, for previews of them.
    Mono,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Style {
    pub(super) family: Family,
    pub(super) size: f32,
    pub(super) line: f32,
    pub(super) weight: i32,
}

pub(super) const BODY: Style = Style {
    family: Family::Text,
    size: 15.0,
    line: 21.0,
    weight: 400,
};
pub(super) const BODY_STRONG: Style = Style {
    weight: 600,
    ..BODY
};
pub(super) const SMALL: Style = Style {
    family: Family::Text,
    size: 14.0,
    line: 19.0,
    weight: 400,
};
pub(super) const SMALL_STRONG: Style = Style {
    weight: 600,
    ..SMALL
};
pub(super) const DETAIL: Style = Style {
    family: Family::Text,
    size: 13.0,
    line: 17.0,
    weight: 400,
};
pub(super) const CAPTION: Style = Style {
    family: Family::Text,
    size: 12.0,
    line: 15.0,
    weight: 400,
};
/// The restaurant name in the header.
pub(super) const TITLE: Style = Style {
    family: Family::Display,
    size: 16.0,
    line: 21.0,
    weight: 600,
};
pub(super) const ICON: Style = Style {
    family: Family::Icons,
    size: 16.0,
    line: 16.0,
    weight: 400,
};

/// The panel, as on the mac: fixed, and the menu scrolls inside it.
const PANEL_WIDTH: f32 = 440.0;
const PANEL_HEIGHT: f32 = 560.0;
const PAD_X: f32 = 18.0;
const CONTENT_TOP: f32 = 17.0;
const CONTENT_BOTTOM: f32 = 17.0;
/// Between the date line, the offers and each group: the space is what
/// separates meals, not rules or cards.
const SECTION_GAP: f32 = 22.0;
const ROW_PAD_X: f32 = 6.0;
const ROW_PAD_Y: f32 = 4.0;
const SIDE_INDENT: f32 = 12.0;
const PRICE_INDENT: f32 = 8.0;
/// One mouse-wheel notch.
const SCROLL_STEP: f32 = 60.0;
const HEADER_PAD_X: f32 = 10.0;
const HEADER_BUTTON_GAP: f32 = 4.0;
/// The info button on dishes with details.
const INFO_BUTTON: f32 = 24.0;
/// Ingredient lines shown before "Show all", as on the mac.
const INGREDIENT_LINES: f32 = 4.0;

/// What a click on one of a dish's buttons does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InfoTarget {
    /// Opens or closes the dish's details.
    Recipe(RecipeExpansionKey),
    /// Shows the open dish's whole ingredient list.
    AllIngredients(RecipeExpansionKey),
    /// Peeks at the published hours (status format).
    Hours,
}

// ---------------------------------------------------------------------------
// Device-independent and device resources.
// ---------------------------------------------------------------------------

pub(super) struct Engine {
    pub(super) dwrite: IDWriteFactory,
    pub(super) target: ID2D1DCRenderTarget,
    formats: Vec<((Family, i32, i32, i32), IDWriteTextFormat)>,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

pub(super) fn with_engine<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Engine::new().ok();
        }
        slot.as_mut().map(f)
    })
}

/// Drops every Direct2D and DirectWrite object, returning their memory.
pub(super) fn release() {
    ENGINE.with(|slot| slot.borrow_mut().take());
}

impl Engine {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                // 96 so one DIP is one pixel; DPI is applied by the scale factor,
                // exactly as the GDI path does.
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let target = d2d.CreateDCRenderTarget(&props)?;
            // WinUI renders text in grayscale, not ClearType.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Self {
                dwrite,
                target,
                formats: Vec::new(),
            })
        }
    }

    fn format(&mut self, style: Style, f: f32) -> Option<IDWriteTextFormat> {
        let key = (
            style.family,
            (style.size * f * 100.0) as i32,
            (style.line * f * 100.0) as i32,
            style.weight,
        );
        if let Some((_, format)) = self.formats.iter().find(|(k, _)| *k == key) {
            return Some(format.clone());
        }
        let family = to_wstring(match style.family {
            Family::Text if win11::has_segoe_ui_variable() => "Segoe UI Variable Text",
            Family::Display if win11::has_segoe_ui_variable() => "Segoe UI Variable Display",
            Family::Icons => win11::icon_font_family(),
            Family::Mono => "Consolas",
            _ => "Segoe UI",
        });
        let locale = to_wstring("");
        unsafe {
            let format = self
                .dwrite
                .CreateTextFormat(
                    PCWSTR(family.as_ptr()),
                    None::<&IDWriteFontCollection>,
                    DWRITE_FONT_WEIGHT(style.weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    style.size * f,
                    PCWSTR(locale.as_ptr()),
                )
                .ok()?;
            // Fluent's fixed line heights, with the baseline where CSS
            // half-leading puts it for Segoe UI.
            let line = style.line * f;
            let _ = format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.8);
            self.formats.push((key, format.clone()));
            Some(format)
        }
    }

    pub(super) fn layout(
        &mut self,
        text: &str,
        style: Style,
        f: f32,
        max_width: f32,
    ) -> Option<Laid> {
        let format = self.format(style, f)?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&wide, &format, max_width.max(1.0), 1.0e6)
                .ok()?;
            Some(Laid { layout, wide })
        }
    }
}

/// A text layout plus the UTF-16 it was built from, for range arithmetic.
pub(super) struct Laid {
    pub(super) layout: IDWriteTextLayout,
    wide: Vec<u16>,
}

impl Laid {
    pub(super) fn metrics(&self) -> DWRITE_TEXT_METRICS {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = self.layout.GetMetrics(&mut metrics);
        }
        metrics
    }

    pub(super) fn height(&self) -> f32 {
        self.metrics().height
    }

    pub(super) fn width(&self) -> f32 {
        self.metrics().widthIncludingTrailingWhitespace
    }

    fn range(start: u32, end: u32) -> DWRITE_TEXT_RANGE {
        DWRITE_TEXT_RANGE {
            startPosition: start,
            length: end.saturating_sub(start),
        }
    }

    /// Where the glyphs' ink actually sits, as (top, bottom) relative to
    /// the layout's top: icon fonts don't fill their line box evenly.
    fn ink_span(&self) -> (f32, f32) {
        unsafe {
            match self.layout.GetOverhangMetrics() {
                Ok(o) => (-o.top, self.layout.GetMaxHeight() + o.bottom),
                Err(_) => (0.0, self.height()),
            }
        }
    }

    pub(super) fn set_weight(&self, start: u32, end: u32, weight: i32) {
        unsafe {
            let _ = self
                .layout
                .SetFontWeight(DWRITE_FONT_WEIGHT(weight), Self::range(start, end));
        }
    }

    pub(super) fn set_ink(&self, start: u32, end: u32, brush: &ID2D1SolidColorBrush) {
        unsafe {
            let _ = self.layout.SetDrawingEffect(brush, Self::range(start, end));
        }
    }

    /// x of the caret before UTF-16 position `pos`, relative to the layout.
    fn caret_x(&self, pos: u32) -> f32 {
        let mut x = 0.0;
        let mut y = 0.0;
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let (pos, trailing) = if pos as usize >= self.wide.len() && pos > 0 {
                (pos - 1, true)
            } else {
                (pos, false)
            };
            let _ = self
                .layout
                .HitTestTextPosition(pos, trailing, &mut x, &mut y, &mut metrics);
        }
        x
    }

    fn lines(&self) -> Vec<DWRITE_LINE_METRICS> {
        let mut count = 0u32;
        unsafe {
            let _ = self.layout.GetLineMetrics(None, &mut count);
            let mut lines = vec![DWRITE_LINE_METRICS::default(); count as usize];
            if self
                .layout
                .GetLineMetrics(Some(&mut lines), &mut count)
                .is_err()
            {
                return Vec::new();
            }
            lines.truncate(count as usize);
            lines
        }
    }

    fn range_rects(&self, start: u32, end: u32) -> Vec<DWRITE_HIT_TEST_METRICS> {
        let mut count = 0u32;
        unsafe {
            let _ = self.layout.HitTestTextRange(
                start,
                end.saturating_sub(start),
                0.0,
                0.0,
                None,
                &mut count,
            );
            let mut rects = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
            if self
                .layout
                .HitTestTextRange(
                    start,
                    end.saturating_sub(start),
                    0.0,
                    0.0,
                    Some(&mut rects),
                    &mut count,
                )
                .is_err()
            {
                return Vec::new();
            }
            rects.truncate(count as usize);
            rects
        }
    }
}

fn utf16_len(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}
impl Laid {
    fn set_italic(&self, start: u32, end: u32) {
        unsafe {
            let _ = self
                .layout
                .SetFontStyle(DWRITE_FONT_STYLE_ITALIC, Self::range(start, end));
        }
    }

    pub(super) fn center(&self) {
        unsafe {
            let _ = self.layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }

    pub(super) fn no_wrap(&self) {
        unsafe {
            let _ = self.layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
    }
}

// ---------------------------------------------------------------------------
// Ink.
// ---------------------------------------------------------------------------

pub(super) fn d2d_color(color: COLORREF, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (color.0 & 0xFF) as f32 / 255.0,
        g: ((color.0 >> 8) & 0xFF) as f32 / 255.0,
        b: ((color.0 >> 16) & 0xFF) as f32 / 255.0,
        a: alpha,
    }
}

/// One brush per colour role, created per pass. A pass with `alpha` below 1
/// is how the open, close and switch animations fade a whole layer.
struct Ink {
    primary: ID2D1SolidColorBrush,
    secondary: ID2D1SolidColorBrush,
    tertiary: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    caution: ID2D1SolidColorBrush,
    selection: ID2D1SolidColorBrush,
    card: ID2D1SolidColorBrush,
    card_stroke: ID2D1SolidColorBrush,
    /// A dish with a watched ingredient: the accent at low alpha.
    tint: ID2D1SolidColorBrush,
    caution_fill: ID2D1SolidColorBrush,
    caution_stroke: ID2D1SolidColorBrush,
}

fn ink(engine: &Engine, t: &Tokens, alpha: f32) -> Option<Ink> {
    let brush = |color: COLORREF, a: f32| unsafe {
        engine
            .target
            .CreateSolidColorBrush(&d2d_color(color, a * alpha), None)
            .ok()
    };
    Some(Ink {
        primary: brush(t.text_primary, 1.0)?,
        secondary: brush(t.text_secondary, 1.0)?,
        tertiary: brush(t.text_tertiary, 1.0)?,
        accent: brush(t.accent_text, 1.0)?,
        caution: brush(t.caution, 1.0)?,
        selection: brush(t.selection, 1.0)?,
        card: brush(t.card, 1.0)?,
        card_stroke: brush(t.card_stroke, 1.0)?,
        tint: brush(t.accent_fill, if t.dark { 0.20 } else { 0.14 })?,
        caution_fill: brush(t.caution, 0.11)?,
        caution_stroke: brush(t.caution, 0.20)?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Primary,
    Secondary,
    Tertiary,
    Accent,
    Caution,
}

#[derive(Debug, Clone, Copy)]
enum Paint {
    Card,
    CardStroke,
    Tint,
    CautionFill,
    CautionStroke,
}

impl Ink {
    fn get(&self, role: Role) -> &ID2D1SolidColorBrush {
        match role {
            Role::Primary => &self.primary,
            Role::Secondary => &self.secondary,
            Role::Tertiary => &self.tertiary,
            Role::Accent => &self.accent,
            Role::Caution => &self.caution,
        }
    }

    fn paint(&self, paint: Paint) -> &ID2D1SolidColorBrush {
        match paint {
            Paint::Card => &self.card,
            Paint::CardStroke => &self.card_stroke,
            Paint::Tint => &self.tint,
            Paint::CautionFill => &self.caution_fill,
            Paint::CautionStroke => &self.caution_stroke,
        }
    }
}

// ---------------------------------------------------------------------------
// Content layout.
// ---------------------------------------------------------------------------

enum Op {
    /// A rounded fill, with an optional 1 px edge drawn inside it.
    Round {
        rect: D2D_RECT_F,
        radius: f32,
        fill: Paint,
        stroke: Option<Paint>,
    },
    Highlight(D2D_RECT_F),
    Text {
        x: f32,
        y: f32,
        laid: Laid,
        role: Role,
    },
}

struct Flow {
    ops: Vec<Op>,
    /// The date line's ops, kept apart so a restaurant switch can hold the
    /// date still while the menu under it slides, as the mac app does.
    date_ops: Vec<Op>,
    /// The date line's hours, apart from the date so each can be held
    /// still or cross-faded on its own.
    hours_ops: Vec<Op>,
    height: f32,
    capture: SelectableLayout,
    /// The info buttons of dishes with details, in content coordinates.
    info: Vec<(D2D_RECT_F, InfoTarget)>,
}

struct FlowParams<'a> {
    f: f32,
    width: f32,
    ink: Option<&'a Ink>,
    favorites: &'a FavoritesSnapshot,
    selection: Option<SelectionRange>,
    /// Where the content area starts on the window, for the captured rows.
    origin_x: f32,
    origin_y: f32,
    language: &'a str,
    mode: LunchItemDisplayMode,
    today: Option<Date>,
}

/// "Paaruoka - 3,10 € / 6,20 €" → ("Paaruoka", Some("3,10 € / 6,20 €")).
fn split_heading(text: &str) -> (&str, Option<&str>) {
    match text.rsplit_once(" - ") {
        Some((name, price)) if price.contains('€') && !name.trim().is_empty() => {
            (name.trim(), Some(price.trim()))
        }
        _ => (text, None),
    }
}

fn is_fi(language: &str) -> bool {
    language == "fi"
}

fn parse_iso(iso: &str) -> Option<Date> {
    let mut parts = iso.trim().split('-');
    let year = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    Date::from_calendar_date(year, time::Month::try_from(month).ok()?, day).ok()
}

/// The date line's text as (strong part, secondary part, is today). Today
/// reads "Today Wed 2 Dec"; any other day is spelled out in full, because
/// that is when the user needs to notice it.
fn date_label(
    iso: &str,
    fallback: &str,
    today: Option<Date>,
    language: &str,
) -> (String, String, bool) {
    let fi = is_fi(language);
    let Some(date) = parse_iso(iso) else {
        return (fallback.to_string(), String::new(), true);
    };
    let weekday = date.weekday().number_days_from_monday() as usize;
    let month = u8::from(date.month()) as usize - 1;
    if today == Some(date) {
        const FI: [&str; 7] = ["ma", "ti", "ke", "to", "pe", "la", "su"];
        const EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        const EN_MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let tail = if fi {
            format!(" {} {}.{}.", FI[weekday], date.day(), month + 1)
        } else {
            format!(" {} {} {}", EN[weekday], date.day(), EN_MONTHS[month])
        };
        let head = if fi { "Tänään" } else { "Today" };
        return (head.to_string(), tail, true);
    }
    const FI_DAYS: [&str; 7] = [
        "maanantai",
        "tiistai",
        "keskiviikko",
        "torstai",
        "perjantai",
        "lauantai",
        "sunnuntai",
    ];
    const FI_MONTHS: [&str; 12] = [
        "tammikuuta",
        "helmikuuta",
        "maaliskuuta",
        "huhtikuuta",
        "toukokuuta",
        "kesäkuuta",
        "heinäkuuta",
        "elokuuta",
        "syyskuuta",
        "lokakuuta",
        "marraskuuta",
        "joulukuuta",
    ];
    const EN_DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    const EN_MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let full = if fi {
        format!(
            "{} {}. {} {}",
            FI_DAYS[weekday],
            date.day(),
            FI_MONTHS[month],
            date.year()
        )
    } else {
        format!(
            "{} {} {} {}",
            EN_DAYS[weekday],
            date.day(),
            EN_MONTHS[month],
            date.year()
        )
    };
    (full, String::new(), false)
}

/// The diet suffix as its own line: "(G, L, VEG)" → "G, L, VEG", with the
/// highlighted codes as UTF-16 ranges into the result.
fn diet_parts(segments: &[(String, bool)]) -> (String, Vec<(u32, u32)>) {
    let mut text = String::new();
    let mut ranges = Vec::new();
    for (segment, highlighted) in segments {
        let start = utf16_len(&text);
        text.push_str(segment);
        if *highlighted {
            ranges.push((start, utf16_len(&text)));
        }
    }
    let (Some(open), Some(close)) = (text.find('('), text.rfind(')')) else {
        return (text.trim().to_string(), ranges);
    };
    if open >= close || !text[..open].trim().is_empty() {
        return (text.trim().to_string(), ranges);
    }
    let inner = text[open + 1..close].to_string();
    let shift = utf16_len(&text[..open + 1]);
    let len = utf16_len(&inner);
    let ranges = ranges
        .into_iter()
        .filter_map(|(s, e)| {
            let s = s.saturating_sub(shift).min(len);
            let e = e.saturating_sub(shift).min(len);
            (s < e).then_some((s, e))
        })
        .collect();
    (inner, ranges)
}

/// Diet codes written inside a dish name, "Kanaa (L, G) ja riisiä", as byte
/// ranges including the brackets. They are drawn in the secondary colour so
/// the dish names read on their own.
fn inline_diet_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut search = 0;
    while let Some(open) = text[search..].find('(').map(|i| i + search) {
        let Some(close) = text[open..].find(')').map(|i| i + open) else {
            break;
        };
        let inner = &text[open + 1..close];
        let mut tokens = inner
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|t| !t.is_empty())
            .peekable();
        let is_diet = tokens.peek().is_some()
            && tokens.all(|t| {
                t.eq_ignore_ascii_case("veg")
                    || (t.chars().count() <= 3
                        && t.chars().all(|c| c.is_uppercase() || c == '*' || c == '+'))
            });
        if is_diet {
            out.push((open, close + 1));
        }
        search = close + 1;
    }
    out
}

struct GroupState {
    offer: bool,
    indent: f32,
    category: String,
    /// Blocks so far: the price header, the dish rows, the category.
    blocks: usize,
    block_gap: f32,
    rows: usize,
}

struct Builder<'e, 'p, 'a> {
    engine: &'e mut Engine,
    p: &'p FlowParams<'a>,
    ops: Vec<Op>,
    capture: SelectableLayout,
    y: f32,
    sections: usize,
    group: Option<GroupState>,
    info: Vec<(D2D_RECT_F, InfoTarget)>,
    /// How many ops at the end of the last date line are its label.
    date_label_ops: usize,
}

impl Builder<'_, '_, '_> {
    fn f(&self) -> f32 {
        self.p.f
    }

    fn w(&self) -> f32 {
        self.p.width
    }

    fn section(&mut self) {
        if self.sections > 0 {
            self.y += SECTION_GAP * self.f();
        }
        self.sections += 1;
    }

    fn block(&mut self) {
        let f = self.f();
        if let Some(group) = self.group.as_mut() {
            if group.blocks > 0 {
                self.y += group.block_gap * f;
            }
            group.blocks += 1;
        }
    }

    fn layout(&mut self, text: &str, style: Style, width: f32) -> Option<Laid> {
        self.engine.layout(text, style, self.p.f, width)
    }

    /// Whether the text names one of the ingredients the user watches.
    fn mentions_watched_ingredient(&self, text: &str) -> bool {
        let watched = &self.p.favorites.ingredient_snippets_lower;
        if watched.is_empty() {
            return false;
        }
        let lower = text.to_lowercase();
        watched
            .iter()
            .any(|s| !s.is_empty() && lower.contains(s.as_str()))
    }

    /// Lays out and places one text block at the current line; returns its height.
    fn put(&mut self, text: &str, style: Style, x: f32, role: Role) -> f32 {
        let width = self.w() - x;
        let Some(laid) = self.layout(text, style, width) else {
            return 0.0;
        };
        let height = laid.height();
        self.ops.push(Op::Text {
            x,
            y: self.y,
            laid,
            role,
        });
        height
    }

    fn finish_group(&mut self) {
        let Some(group) = self.group.take() else {
            return;
        };
        if !group.offer
            && self.p.mode == LunchItemDisplayMode::Standard
            && !group.category.is_empty()
        {
            self.group = Some(group);
            self.block();
            let group = self.group.take().expect("just set");
            let h = self.put(&group.category, DETAIL, group.indent, Role::Secondary);
            self.y += h;
        }
    }

    fn group_start(&mut self, offer: bool, price: Option<&str>, category: &str) {
        let f = self.f();
        if offer && self.group.as_ref().is_some_and(|g| g.offer) {
            self.y += 10.0 * f;
            return;
        }
        self.finish_group();
        self.section();
        let mode = self.p.mode;
        let block_gap = match mode {
            LunchItemDisplayMode::Classic => 10.0,
            LunchItemDisplayMode::Standard => 9.0,
            LunchItemDisplayMode::Compact => 5.0,
        };
        let indent = if mode != LunchItemDisplayMode::Classic && price.is_some() {
            PRICE_INDENT * f
        } else {
            0.0
        };
        self.group = Some(GroupState {
            offer,
            indent,
            category: category.to_string(),
            blocks: 0,
            block_gap,
            rows: 0,
        });
        if offer {
            return;
        }
        match mode {
            LunchItemDisplayMode::Classic => {
                if category.is_empty() && price.is_none() {
                    return;
                }
                self.block();
                if !category.is_empty() {
                    let h = self.put(category, BODY_STRONG, 0.0, Role::Primary);
                    self.y += h;
                }
                if let Some(price) = price {
                    if !category.is_empty() {
                        self.y += 3.0 * f;
                    }
                    let h = self.put(price, SMALL, 0.0, Role::Secondary);
                    self.y += h;
                }
            }
            LunchItemDisplayMode::Standard | LunchItemDisplayMode::Compact => {
                if let Some(price) = price {
                    self.block();
                    let style = if mode == LunchItemDisplayMode::Compact {
                        SMALL_STRONG
                    } else {
                        BODY_STRONG
                    };
                    let h = self.put(price, style, 0.0, Role::Primary);
                    self.y += h;
                }
            }
        }
    }

    fn offer_heading(&mut self, text: &str) {
        let (label, price) = split_heading(text);
        let joined = match price {
            Some(price) => format!("{price}  {label}"),
            None => label.to_string(),
        };
        let w = self.w();
        let Some(laid) = self.layout(&joined, BODY, w) else {
            return;
        };
        if let Some(price) = price {
            laid.set_weight(0, utf16_len(price), 600);
        }
        let h = laid.height();
        self.ops.push(Op::Text {
            x: 0.0,
            y: self.y,
            laid,
            role: Role::Primary,
        });
        self.y += h;
    }

    #[allow(clippy::too_many_arguments)]
    fn menu_item(
        &mut self,
        main: &str,
        suffix_segments: &[(String, bool)],
        recipe_key: Option<RecipeExpansionKey>,
        ingredient_alert: bool,
        is_side: bool,
    ) {
        let f = self.f();
        let w = self.w();
        let compact = self.p.mode == LunchItemDisplayMode::Compact;
        let indent = self.group.as_ref().map(|g| g.indent).unwrap_or(0.0);
        let rows = self.group.as_ref().map(|g| g.rows).unwrap_or(0);
        if rows == 0 {
            self.block();
        } else if !compact {
            self.y += 2.0 * f;
        }
        if let Some(group) = self.group.as_mut() {
            group.rows += 1;
        }

        let x0 = indent + if is_side { SIDE_INDENT * f } else { 0.0 };
        let text_x = x0 + ROW_PAD_X * f;
        let favorite_ranges = favorite_match_ranges(main, self.p.favorites);
        let favorite = !favorite_ranges.is_empty();
        let info_size = INFO_BUTTON * f;
        let accessory = if favorite { 7.0 * f + 10.0 * f } else { 0.0 }
            + if recipe_key.is_some() {
                7.0 * f + info_size
            } else {
                0.0
            };
        let text_w = (w - text_x - ROW_PAD_X * f - accessory).max(40.0 * f);

        let (diets, diet_highlights) = diet_parts(suffix_segments);
        let mut text = main.to_string();
        let main16 = utf16_len(main);
        if compact && !diets.is_empty() {
            text.push_str("  ");
            text.push_str(&diets);
        }
        let base = if compact { SMALL } else { BODY };
        let style = Style {
            weight: if is_side { 400 } else { 500 },
            ..base
        };
        let role = if is_side {
            Role::Secondary
        } else {
            Role::Primary
        };
        let Some(laid) = self.layout(&text, style, text_w) else {
            return;
        };
        // The part of the name a favourite matched is bold, so it's clear
        // what the star is for.
        for (s, e) in &favorite_ranges {
            laid.set_weight(utf16_len(&main[..*s]), utf16_len(&main[..*e]), 700);
        }
        let inline = inline_diet_ranges(main);
        if let Some(ink) = self.p.ink {
            for (s, e) in &inline {
                laid.set_ink(
                    utf16_len(&main[..*s]),
                    utf16_len(&main[..*e]),
                    &ink.secondary,
                );
            }
            if compact && !diets.is_empty() {
                let start = main16 + 2;
                laid.set_weight(main16, utf16_len(&text), 400);
                laid.set_ink(main16, utf16_len(&text), &ink.secondary);
                for (s, e) in &diet_highlights {
                    laid.set_ink(start + s, start + e, &ink.accent);
                }
            }
        }
        let name_h = laid.height();

        let diet_laid = if !compact && !diets.is_empty() {
            self.layout(&diets, DETAIL, text_w).inspect(|laid| {
                if let Some(ink) = self.p.ink {
                    for (s, e) in &diet_highlights {
                        laid.set_ink(*s, *e, &ink.accent);
                    }
                }
            })
        } else {
            None
        };
        let diet_gap = 3.0 * f;
        let diet_h = diet_laid
            .as_ref()
            .map(|l| diet_gap + l.height())
            .unwrap_or(0.0);
        let row_h = 2.0 * ROW_PAD_Y * f + name_h + diet_h;
        let top = self.y;
        let text_y = top + ROW_PAD_Y * f;
        // The star and (i) sit on the middle of the whole row, so they
        // stay centred in the tint when a diet line hangs below the name.
        let accessory_mid = top + row_h / 2.0;

        if ingredient_alert {
            self.ops.push(Op::Round {
                rect: D2D_RECT_F {
                    left: x0,
                    top,
                    right: w,
                    bottom: top + row_h,
                },
                radius: 6.0 * f,
                fill: Paint::Tint,
                stroke: None,
            });
        }

        let item_id = self.capture.items.len();
        self.capture.items.push(main.to_string());
        self.capture.item_recipe_keys.push(recipe_key);
        self.capture.item_ingredient_flags.push(false);
        capture_rows(
            &mut self.capture,
            item_id,
            main,
            0,
            &laid,
            text_x,
            text_y,
            self.p,
        );
        if let Some(selection) = self.p.selection.filter(|s| s.item_id == item_id) {
            let s = utf16_len(&main[..selection.start.min(main.len())]);
            let e = utf16_len(&main[..selection.end.min(main.len())]);
            for rect in laid.range_rects(s, e) {
                self.ops.push(Op::Highlight(D2D_RECT_F {
                    left: text_x + rect.left,
                    top: text_y + rect.top,
                    right: text_x + rect.left + rect.width,
                    bottom: text_y + rect.top + rect.height,
                }));
            }
        }
        self.ops.push(Op::Text {
            x: text_x,
            y: text_y,
            laid,
            role,
        });
        if let Some(diet) = diet_laid {
            self.ops.push(Op::Text {
                x: text_x,
                y: text_y + name_h + diet_gap,
                laid: diet,
                role: Role::Secondary,
            });
        }
        if favorite {
            let star = Style {
                size: 10.0,
                line: 10.0,
                ..ICON
            };
            let glyph = String::from_utf16_lossy(&[win11::GLYPH_STAR_FILL]);
            if let Some(icon) = self.layout(&glyph, star, 20.0 * f) {
                let m = icon.metrics();
                let right = w
                    - ROW_PAD_X * f
                    - if recipe_key.is_some() {
                        info_size + 7.0 * f
                    } else {
                        0.0
                    };
                let (ink_top, ink_bottom) = icon.ink_span();
                self.ops.push(Op::Text {
                    x: right - m.width,
                    y: accessory_mid - (ink_top + ink_bottom) / 2.0,
                    laid: icon,
                    role: Role::Primary,
                });
            }
        }
        if let Some(key) = recipe_key {
            // As on the mac, the click target overhangs the row rather
            // than making rows with details taller than rows without.
            let expanded = expanded_recipe_key() == Some(key);
            let glyph = if expanded {
                win11::GLYPH_INFO_FILL
            } else {
                win11::GLYPH_INFO
            };
            let left = w - ROW_PAD_X * f - info_size;
            let top = accessory_mid - info_size / 2.0;
            let style = Style {
                size: 14.0,
                line: 14.0,
                ..ICON
            };
            let text = String::from_utf16_lossy(&[glyph]);
            if let Some(icon) = self.layout(&text, style, info_size) {
                let m = icon.metrics();
                let (ink_top, ink_bottom) = icon.ink_span();
                self.ops.push(Op::Text {
                    x: left + (info_size - m.width) / 2.0 - m.left,
                    y: accessory_mid - (ink_top + ink_bottom) / 2.0,
                    laid: icon,
                    role: Role::Secondary,
                });
            }
            self.info.push((
                D2D_RECT_F {
                    left,
                    top,
                    right: left + info_size,
                    bottom: top + info_size,
                },
                InfoTarget::Recipe(key),
            ));
        }
        self.y += row_h;
    }

    fn date_line(
        &mut self,
        iso: &str,
        date: &str,
        hours: &str,
        status: HoursStatus,
        peekable: bool,
    ) {
        let f = self.f();
        let w = self.w();
        self.section();
        let mut hours_w = 0.0;
        let mut height = 0.0f32;
        if !hours.is_empty() {
            if let Some(laid) = self.layout(
                hours,
                Style {
                    weight: 500,
                    ..BODY
                },
                w,
            ) {
                laid.no_wrap();
                let len = laid.wide.len() as u32;
                if status == HoursStatus::ClosingSoon {
                    laid.set_italic(0, len);
                }
                hours_w = laid.width();
                height = height.max(laid.height());
                if peekable {
                    let h = laid.height();
                    self.info.push((
                        D2D_RECT_F {
                            left: w - hours_w - 4.0 * f,
                            top: self.y - 2.0 * f,
                            right: w + 4.0 * f,
                            bottom: self.y + h + 2.0 * f,
                        },
                        InfoTarget::Hours,
                    ));
                }
                self.ops.push(Op::Text {
                    x: w - hours_w,
                    y: self.y,
                    laid,
                    role: if status == HoursStatus::Closed {
                        Role::Secondary
                    } else {
                        Role::Primary
                    },
                });
            }
        }
        // The hours come first in `ops`; the date label's two pieces last.
        // The label is two layouts rather than one with a coloured range,
        // so each piece takes the ink it is drawn with: a brush baked into
        // the layout would fade along with the menu during a switch.
        let (head, tail, today) = date_label(iso, date, self.p.today, self.p.language);
        let left_w = (w - hours_w - if hours_w > 0.0 { 12.0 * f } else { 0.0 }).max(40.0 * f);
        self.date_label_ops = 0;
        let mut head_w = 0.0;
        if let Some(laid) = self.layout(&head, BODY_STRONG, left_w) {
            laid.no_wrap();
            head_w = laid.width();
            height = height.max(laid.height());
            self.ops.push(Op::Text {
                x: 0.0,
                y: self.y,
                laid,
                role: if today { Role::Primary } else { Role::Caution },
            });
            self.date_label_ops += 1;
        }
        if !tail.is_empty() {
            if let Some(laid) = self.layout(&tail, BODY, (left_w - head_w).max(1.0)) {
                laid.no_wrap();
                height = height.max(laid.height());
                self.ops.push(Op::Text {
                    x: head_w,
                    y: self.y,
                    laid,
                    role: Role::Secondary,
                });
                self.date_label_ops += 1;
            }
        }
        self.y += height;
    }

    fn closure_notice(&mut self, text: &str) {
        let f = self.f();
        let w = self.w();
        self.finish_group();
        self.section();
        let pad = 12.0 * f;
        let icon_w = ICON.size * f;
        let text_x = pad + icon_w + 10.0 * f;
        let top = self.y;
        let glyph = String::from_utf16_lossy(&[win11::GLYPH_CALENDAR]);
        let mut height = icon_w;
        if let Some(laid) = self.layout(text, BODY, w - text_x - pad) {
            height = height.max(laid.height());
            self.ops.push(Op::Text {
                x: text_x,
                y: top + pad,
                laid,
                role: Role::Primary,
            });
        }
        if let Some(icon) = self.layout(&glyph, ICON, icon_w * 2.0) {
            self.ops.push(Op::Text {
                x: pad,
                y: top + pad + 2.0 * f,
                laid: icon,
                role: Role::Caution,
            });
        }
        self.y = top + height + 2.0 * pad;
        self.ops.insert(
            0,
            Op::Round {
                rect: D2D_RECT_F {
                    left: 0.0,
                    top,
                    right: w,
                    bottom: self.y,
                },
                radius: 9.0 * f,
                fill: Paint::CautionFill,
                stroke: Some(Paint::CautionStroke),
            },
        );
    }

    /// The mac app's empty state: an icon, a title and a sentence, centred.
    fn empty_state(&mut self, glyph: Option<u16>, title: &str, description: &str) {
        let f = self.f();
        let w = self.w();
        self.finish_group();
        self.section();
        self.y += 45.0 * f;
        if let Some(glyph) = glyph {
            let style = Style {
                size: 30.0,
                line: 30.0,
                ..ICON
            };
            let text = String::from_utf16_lossy(&[glyph]);
            if let Some(laid) = self.layout(&text, style, w) {
                laid.center();
                let h = laid.height();
                self.ops.push(Op::Text {
                    x: 0.0,
                    y: self.y,
                    laid,
                    role: Role::Secondary,
                });
                self.y += h + 12.0 * f;
            }
        }
        for (text, style, role, gap) in [
            (title, BODY_STRONG, Role::Primary, 4.0),
            (description, DETAIL, Role::Secondary, 0.0),
        ] {
            if text.is_empty() {
                continue;
            }
            if let Some(laid) = self.layout(text, style, w) {
                laid.center();
                let h = laid.height();
                self.ops.push(Op::Text {
                    x: 0.0,
                    y: self.y,
                    laid,
                    role,
                });
                self.y += h + gap * f;
            }
        }
    }

    /// Nutrition per 100 g as the iOS app shows it: the amounts large and
    /// side by side, each with its name under it. Four columns when they
    /// fit, otherwise two.
    fn nutrition_grid(&mut self, label: &str, cells: &[(String, String)], x: f32, inner: f32) {
        let f = self.f();
        let heading = format!("{label} / 100 g");
        if let Some(laid) = self.layout(&heading, CAPTION, inner) {
            let h = laid.height();
            self.ops.push(Op::Text {
                x,
                y: self.y,
                laid,
                role: Role::Secondary,
            });
            self.y += h + 4.0 * f;
        }
        let amount_style = Style {
            size: 16.0,
            line: 21.0,
            weight: 600,
            ..BODY
        };
        let gap = 8.0 * f;
        let mut laid_cells = Vec::with_capacity(cells.len());
        let mut widest = 0.0f32;
        for (amount, name) in cells {
            let (Some(a), Some(n)) = (
                self.layout(amount, amount_style, inner),
                self.layout(name, DETAIL, inner),
            ) else {
                continue;
            };
            a.no_wrap();
            n.no_wrap();
            widest = widest.max(a.width()).max(n.width());
            laid_cells.push((a, n));
        }
        if laid_cells.is_empty() {
            return;
        }
        let mut columns = laid_cells.len();
        while columns > 1 && (inner + gap) / columns as f32 - gap < widest {
            columns = (columns / 2).max(1);
        }
        let column_w = (inner + gap) / columns as f32;
        let mut row_h = 0.0f32;
        for (idx, (amount, name)) in laid_cells.into_iter().enumerate() {
            let col = idx % columns;
            if idx > 0 && col == 0 {
                self.y += row_h + 6.0 * f;
                row_h = 0.0;
            }
            let cx = x + col as f32 * column_w;
            let ah = amount.height();
            let nh = name.height();
            self.ops.push(Op::Text {
                x: cx,
                y: self.y,
                laid: amount,
                role: Role::Primary,
            });
            self.ops.push(Op::Text {
                x: cx,
                y: self.y + ah,
                laid: name,
                role: Role::Secondary,
            });
            row_h = row_h.max(ah + nh);
        }
        self.y += row_h;
    }

    fn recipe_detail(&mut self, rows: &[RecipeDetailRow]) {
        let f = self.f();
        let w = self.w();
        let x0 = self.group.as_ref().map(|g| g.indent).unwrap_or(0.0) + ROW_PAD_X * f;
        self.y += 6.0 * f;
        let top = self.y;
        let pad = 10.0 * f;
        let inner = w - x0 - 2.0 * pad;
        let x = x0 + pad;
        self.y += pad;
        for (idx, row) in rows.iter().enumerate() {
            if idx > 0 {
                self.y += 8.0 * f;
            }
            if !row.cells.is_empty() {
                self.nutrition_grid(&row.label, &row.cells, x, inner);
                continue;
            }
            if let Some(label) = self.layout(&row.label, CAPTION, inner) {
                let height = label.height();
                self.ops.push(Op::Text {
                    x,
                    y: self.y,
                    laid: label,
                    role: Role::Secondary,
                });
                self.y += height + 2.0 * f;
            }
            if let Some(value) = self.layout(&row.value, SMALL, inner) {
                // A long ingredient list starts cut to a few lines with
                // "Show all" under it, as on the mac; one that mentions a
                // watched ingredient starts in full so the match shows.
                let open_key = expanded_recipe_key();
                let lines = value.lines();
                let cut = row.selectable
                    && lines.len() as f32 > INGREDIENT_LINES
                    && open_key.is_some_and(|key| !ingredients_in_full(key))
                    && !self.mentions_watched_ingredient(&row.value);
                let visible_h = if cut {
                    let h: f32 = lines
                        .iter()
                        .take(INGREDIENT_LINES as usize)
                        .map(|line| line.height)
                        .sum();
                    unsafe {
                        let _ = value.layout.SetMaxHeight(h + 0.5);
                        if let Ok(sign) =
                            self.engine.dwrite.CreateEllipsisTrimmingSign(&value.layout)
                        {
                            let trimming = DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_WORD,
                                delimiter: 0,
                                delimiterCount: 0,
                            };
                            let _ = value.layout.SetTrimming(&trimming, &sign);
                        }
                    }
                    Some(h)
                } else {
                    None
                };
                if row.selectable {
                    let item_id = self.capture.items.len();
                    self.capture.items.push(row.value.clone());
                    self.capture.item_recipe_keys.push(None);
                    self.capture.item_ingredient_flags.push(true);
                    capture_rows(
                        &mut self.capture,
                        item_id,
                        &row.value,
                        0,
                        &value,
                        x,
                        self.y,
                        self.p,
                    );
                    // Hidden lines can't be selected.
                    if let Some(h) = visible_h {
                        let first = self
                            .capture
                            .rows
                            .iter()
                            .filter(|r| r.item_id == item_id)
                            .map(|r| r.top)
                            .min();
                        if let Some(first) = first {
                            let limit = first + h.round() as i32 - 1;
                            self.capture
                                .rows
                                .retain(|r| r.item_id != item_id || r.top < limit);
                        }
                    }
                }
                let height = visible_h.unwrap_or_else(|| value.height());
                self.ops.push(Op::Text {
                    x,
                    y: self.y,
                    laid: value,
                    role: Role::Primary,
                });
                self.y += height;
                if let (Some(_), Some(key)) = (visible_h, open_key) {
                    let label = if self.p.language == "fi" {
                        "Näytä kaikki"
                    } else {
                        "Show all"
                    };
                    if let Some(link) = self.layout(label, SMALL_STRONG, inner) {
                        link.no_wrap();
                        let (lw, lh) = (link.width(), link.height());
                        self.y += 3.0 * f;
                        self.info.push((
                            D2D_RECT_F {
                                left: x - 4.0 * f,
                                top: self.y - 2.0 * f,
                                right: x + lw + 4.0 * f,
                                bottom: self.y + lh + 2.0 * f,
                            },
                            InfoTarget::AllIngredients(key),
                        ));
                        self.ops.push(Op::Text {
                            x,
                            y: self.y,
                            laid: link,
                            role: Role::Accent,
                        });
                        self.y += lh;
                    }
                }
            }
        }
        self.y += pad;
        self.ops.insert(
            0,
            Op::Round {
                rect: D2D_RECT_F {
                    left: x0,
                    top,
                    right: w,
                    bottom: self.y,
                },
                radius: 7.0 * f,
                fill: Paint::Card,
                stroke: Some(Paint::CardStroke),
            },
        );
    }
}

fn flow(engine: &mut Engine, lines: &[Line], p: &FlowParams<'_>) -> Flow {
    let mut b = Builder {
        engine,
        p,
        ops: Vec::new(),
        capture: SelectableLayout::default(),
        y: 0.0,
        sections: 0,
        group: None,
        info: Vec::new(),
        date_label_ops: 0,
    };
    let mut date_ops = Vec::new();
    let mut hours_ops = Vec::new();
    let no_menu = crate::format::text_for(p.language, "noMenu");
    let loading = crate::format::text_for(p.language, "loading");
    let fi = is_fi(p.language);

    for line in lines {
        let in_offer = b.group.as_ref().is_some_and(|g| g.offer);
        let in_dishes = b.group.as_ref().is_some_and(|g| !g.offer);
        match line {
            Line::GroupStart {
                offer,
                price,
                category,
            } => b.group_start(*offer, price.as_deref(), category),
            Line::Heading(text) => {
                if in_offer {
                    b.offer_heading(text);
                } else if !in_dishes {
                    b.section();
                    let h = b.put(text, BODY_STRONG, 0.0, Role::Primary);
                    b.y += h;
                }
            }
            Line::Subheading { text, .. } => {
                if !in_dishes {
                    let h = b.put(text, DETAIL, 0.0, Role::Secondary);
                    b.y += h;
                }
            }
            Line::DateTime {
                iso,
                date,
                hours,
                hours_status,
                peekable,
                ..
            } => {
                let start = b.ops.len();
                b.date_line(iso, date, hours, *hours_status, *peekable);
                let mut added: Vec<Op> = b.ops.drain(start..).collect();
                let label_at = added.len().saturating_sub(b.date_label_ops);
                date_ops.extend(added.drain(label_at..));
                hours_ops.extend(added);
            }
            Line::Text(text) if in_offer => {
                b.y += 3.0 * b.f();
                let h = b.put(text, DETAIL, 0.0, Role::Secondary);
                b.y += h;
            }
            Line::Text(text) if *text == no_menu => b.empty_state(
                Some(win11::GLYPH_DINING),
                if fi { "Ei lounasta" } else { "No lunch" },
                if fi {
                    "Ravintolalle ei ole julkaistu ruokalistaa."
                } else {
                    "No menu was published for this restaurant."
                },
            ),
            Line::Text(text) if *text == loading => b.empty_state(
                None,
                "",
                if fi {
                    "Ladataan päivän ruokalistaa…"
                } else {
                    "Loading today’s menu…"
                },
            ),
            Line::Text(text) => {
                b.finish_group();
                b.section();
                let h = b.put(text, BODY, 0.0, Role::Primary);
                b.y += h;
            }
            Line::StatusText(text) => {
                b.finish_group();
                b.section();
                let h = b.put(text, SMALL, 0.0, Role::Secondary);
                b.y += h;
            }
            Line::StaleNotice(text) => {
                b.finish_group();
                b.section();
                let h = b.put(text, SMALL_STRONG, 0.0, Role::Caution);
                b.y += h;
            }
            Line::ClosureNotice(text) => b.closure_notice(text),
            Line::MenuItem {
                main,
                suffix_segments,
                recipe_key,
                ingredient_alert,
                is_side,
                ..
            } => b.menu_item(
                main,
                suffix_segments,
                *recipe_key,
                *ingredient_alert,
                *is_side,
            ),
            Line::RecipeDetail { rows } => b.recipe_detail(rows),
            Line::Spacer => {}
        }
    }
    b.finish_group();

    // Fills sit under everything; text and highlights keep their order.
    let mut ops = b.ops;
    ops.sort_by_key(|op| !matches!(op, Op::Round { .. }));
    Flow {
        ops,
        date_ops,
        hours_ops,
        height: b.y,
        capture: b.capture,
        info: b.info,
    }
}

/// Reports one item's lines as selectable rows, in window pixels, with a
/// boundary at every character of `main` (byte offsets local to the row, x
/// offsets from the row's left edge), which is what `interaction.rs` reads.
#[allow(clippy::too_many_arguments)]
fn capture_rows(
    capture: &mut SelectableLayout,
    item_id: usize,
    main: &str,
    main_start16: u32,
    laid: &Laid,
    x: f32,
    y: f32,
    p: &FlowParams<'_>,
) {
    // (byte offset, utf16 offset) at every char boundary of `main`.
    let mut marks = Vec::with_capacity(main.len() + 1);
    let mut u16_pos = main_start16;
    for (byte, ch) in main.char_indices() {
        marks.push((byte, u16_pos));
        u16_pos += ch.len_utf16() as u32;
    }
    marks.push((main.len(), u16_pos));
    let main_end16 = u16_pos;

    let mut line_start = 0u32;
    let mut line_top = 0.0f32;
    for line in laid.lines() {
        let line_end = line_start + line.length;
        let s16 = line_start.max(main_start16);
        let e16 = (line_end - line.trailingWhitespaceLength.min(line.length)).min(main_end16);
        if s16 < e16 {
            let row_marks: Vec<(usize, u32)> = marks
                .iter()
                .copied()
                .filter(|(_, u)| *u >= s16 && *u <= e16)
                .collect();
            if let (Some(first), Some(last)) = (row_marks.first(), row_marks.last()) {
                let left = laid.caret_x(first.1);
                let boundaries = row_marks
                    .iter()
                    .map(|(byte, u)| SelectableBoundary {
                        byte_index: byte - first.0,
                        x_offset: (laid.caret_x(*u) - left).round() as i32,
                    })
                    .collect();
                let top = (p.origin_y + y + line_top).round() as i32;
                capture.rows.push(SelectableRow {
                    item_id,
                    start: first.0,
                    end: last.0,
                    left: (p.origin_x + x + left).round() as i32,
                    top,
                    bottom: top + line.height.round() as i32,
                    boundaries: Arc::new(boundaries),
                });
            }
        }
        line_start = line_end;
        line_top += line.height;
    }
}

// ---------------------------------------------------------------------------
// Sizing and scrolling.
// ---------------------------------------------------------------------------

/// Fluent sizes are design units at 100%. The app's "normal" widget scale is
/// 1.25, so that is mapped to native size: normal looks like the system, and
/// small and large step down and up from it.
fn fluent_factor(scale: &PopupScale) -> f32 {
    scale.factor / 1.25
}

/// The popup size for the Windows 11 theme: fixed, like the mac panel, so
/// it never jumps between restaurants. Long menus scroll.
pub(super) fn desired_size(state: &AppState, dpi_y: i32) -> Option<(i32, i32)> {
    let scale = popup_scale_for_dpi(&state.settings, dpi_y);
    let f = fluent_factor(&scale);
    Some((
        (PANEL_WIDTH * f).round() as i32,
        (PANEL_HEIGHT * f).round() as i32,
    ))
}

#[derive(Default)]
struct Scroll {
    hwnd: isize,
    restaurant: String,
    offset: f32,
    max: f32,
    step: f32,
}

thread_local! {
    static SCROLL: RefCell<Scroll> = RefCell::new(Scroll::default());
}

/// Scrolls the menu by wheel notches (positive is up, as `WM_MOUSEWHEEL`
/// reports it). Returns false at either end, so the caller can do
/// something else with the wheel there.
pub(super) fn scroll_by(hwnd: HWND, notches: f32) -> bool {
    SCROLL.with(|slot| {
        let mut scroll = slot.borrow_mut();
        if scroll.hwnd != hwnd.0 as isize || scroll.max <= 0.0 {
            return false;
        }
        let next = (scroll.offset - notches * scroll.step).clamp(0.0, scroll.max);
        if (next - scroll.offset).abs() < 0.5 {
            return false;
        }
        scroll.offset = next;
        true
    })
}

/// Back to the top, for the next time the popup opens.
pub(super) fn reset_scroll() {
    SCROLL.with(|slot| {
        let mut scroll = slot.borrow_mut();
        scroll.offset = 0.0;
        scroll.restaurant.clear();
    });
}

/// The offset to draw with; a new restaurant starts at the top.
fn scroll_offset(hwnd: HWND, restaurant: &str, step: f32) -> f32 {
    SCROLL.with(|slot| {
        let mut scroll = slot.borrow_mut();
        if scroll.hwnd != hwnd.0 as isize || scroll.restaurant != restaurant {
            scroll.hwnd = hwnd.0 as isize;
            scroll.restaurant = restaurant.to_string();
            scroll.offset = 0.0;
        }
        scroll.step = step;
        scroll.offset
    })
}

fn set_scroll_extent(max: f32) -> f32 {
    SCROLL.with(|slot| {
        let mut scroll = slot.borrow_mut();
        scroll.max = max.max(0.0);
        scroll.offset = scroll.offset.clamp(0.0, scroll.max);
        scroll.offset
    })
}

thread_local! {
    static INFO_BUTTONS: RefCell<(isize, Vec<(RECT, InfoTarget)>)> =
        const { RefCell::new((0, Vec::new())) };
}

fn store_info_buttons(hwnd: HWND, buttons: Vec<(RECT, InfoTarget)>) {
    INFO_BUTTONS.with(|slot| *slot.borrow_mut() = (hwnd.0 as isize, buttons));
}

/// The dish button under the point, in window pixels.
pub(super) fn info_button_at(hwnd: HWND, x: i32, y: i32) -> Option<InfoTarget> {
    INFO_BUTTONS.with(|slot| {
        let slot = slot.borrow();
        if slot.0 != hwnd.0 as isize {
            return None;
        }
        slot.1
            .iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(_, key)| *key)
    })
}

// ---------------------------------------------------------------------------
// Painting.
// ---------------------------------------------------------------------------

/// Paints a full frame into `hdc`. Returns false if Direct2D is unavailable,
/// in which case the caller falls back to the GDI renderer.
pub(super) fn paint(hwnd: HWND, hdc: HDC, rect: &RECT, state: &AppState) -> bool {
    let theme = &state.settings.theme;
    let tokens = win11::tokens(theme);
    let dpi_y = unsafe { GetDeviceCaps(hdc, LOGPIXELSY) };
    let scale = popup_scale_for_dpi(&state.settings, dpi_y);
    let f = fluent_factor(&scale);
    let width = (rect.right - rect.left) as f32;
    let height = (rect.bottom - rect.top) as f32;
    let header_h = scale.header_height as f32;
    let animation = current_animation_frame(hwnd);
    let favorites = current_favorites_snapshot();
    let today = helsinki_today();
    let pad = PAD_X * f;
    let viewport = D2D_RECT_F {
        left: 0.0,
        top: header_h,
        right: width,
        bottom: height,
    };
    let mut offset = scroll_offset(hwnd, &state.settings.restaurant_code, SCROLL_STEP * f);

    let drawn = with_engine(|engine| unsafe {
        if engine.target.BindDC(hdc, rect).is_err() {
            return false;
        }
        engine.target.BeginDraw();
        engine.target.Clear(Some(&d2d_color(tokens.surface, 1.0)));

        // Lays out and draws one copy of the content; `dy` is extra offset
        // for the animations. `date` is the date line's own alpha and offset,
        // or None to leave it out.
        let mut layer = |engine: &mut Engine,
                         lines: &[Line],
                         alpha: f32,
                         dy: f32,
                         live: bool,
                         date: Option<(f32, f32)>,
                         hours: Option<(f32, f32)>|
         -> Option<(SelectableLayout, f32)> {
            let ink = ink(engine, &tokens, alpha)?;
            let selection = if live {
                current_selection_range(hwnd)
            } else {
                None
            };
            let params = FlowParams {
                f,
                width: width - 2.0 * pad,
                ink: Some(&ink),
                favorites: &favorites,
                selection,
                origin_x: pad,
                origin_y: header_h + CONTENT_TOP * f,
                language: &state.settings.language,
                mode: state.settings.lunch_item_display_mode,
                today,
            };
            let laid = flow(engine, lines, &params);
            let total = (CONTENT_TOP + CONTENT_BOTTOM) * f + laid.height;
            if live {
                offset = set_scroll_extent(total - (height - header_h));
            }
            let oy = header_h + CONTENT_TOP * f - offset + dy;
            engine
                .target
                .PushAxisAlignedClip(&viewport, D2D1_ANTIALIAS_MODE_ALIASED);
            for op in &laid.ops {
                draw_op(engine, &ink, op, pad, oy, f);
            }
            for (part, ops) in [(date, &laid.date_ops), (hours, &laid.hours_ops)] {
                let Some((part_alpha, part_dy)) = part else {
                    continue;
                };
                let part_oy = oy - dy + part_dy;
                if let Some(part_ink) = self::ink(engine, &tokens, part_alpha) {
                    for op in ops {
                        draw_op(engine, &part_ink, op, pad, part_oy, f);
                    }
                }
            }
            engine.target.PopAxisAlignedClip();
            if live {
                let base = header_h + CONTENT_TOP * f + dy - offset;
                let buttons = laid
                    .info
                    .iter()
                    .map(|(r, key)| {
                        let rect = RECT {
                            left: (pad + r.left).round() as i32,
                            top: (base + r.top).round() as i32,
                            right: (pad + r.right).round() as i32,
                            bottom: (base + r.bottom).round() as i32,
                        };
                        (rect, *key)
                    })
                    .filter(|(rect, _)| rect.top >= header_h as i32 && rect.bottom <= height as i32)
                    .collect();
                store_info_buttons(hwnd, buttons);
            }
            let mut capture = laid.capture;
            let shift = (dy - offset).round() as i32;
            capture.rows.retain_mut(|row| {
                row.top += shift;
                row.bottom += shift;
                row.top >= header_h as i32 && row.bottom <= height as i32
            });
            Some((capture, total))
        };

        let shift = scale.switch_offset_px as f32;
        let title = match &animation {
            None => {
                let lines = build_lines(state);
                if let Some((mut captured, total)) =
                    layer(engine, &lines, 1.0, 0.0, true, Some((1.0, 0.0)), Some((1.0, 0.0)))
                {
                    captured.hwnd = hwnd;
                    store_selection_layout(captured);
                    draw_scroll_indicator(
                        engine, &tokens, f, width, header_h, height, total, offset,
                    );
                }
                header_title(state)
            }
            Some(frame) => {
                clear_selection_layout(hwnd);
                store_info_buttons(hwnd, Vec::new());
                match frame {
                    PopupAnimationFrame::Open {
                        lines,
                        title,
                        progress,
                    } => {
                        let p = progress.clamp(0.0, 1.0);
                        let dy = (1.0 - p) * shift;
                        layer(engine, lines, p, dy, false, Some((p, dy)), Some((p, dy)));
                        title.clone()
                    }
                    PopupAnimationFrame::Close {
                        lines,
                        title,
                        progress,
                    } => {
                        let a = 1.0 - progress.clamp(0.0, 1.0);
                        layer(engine, lines, a, 0.0, false, Some((a, 0.0)), Some((a, 0.0)));
                        title.clone()
                    }
                    PopupAnimationFrame::Switch {
                        old_lines,
                        new_lines,
                        new_title,
                        direction,
                        progress,
                        ..
                    } => {
                        // As on the mac: the old menu fades out in place
                        // while the new one slides in from the side it was
                        // asked for, starting faint rather than invisible.
                        // The date line stays put: the date drawn once when
                        // it is the same day, the hours drawn once when they
                        // read the same and cross-faded in place otherwise.
                        let p = progress.clamp(0.0, 1.0);
                        let _ = direction;
                        let old_a = (1.0 - p * 2.0).max(0.0);
                        let new_a = 0.35 + 0.65 * p;
                        let (same_day, same_hours) = date_line_matches(old_lines, new_lines);
                        let still = |same: bool| {
                            if same {
                                (None, Some((1.0, 0.0)))
                            } else {
                                (Some((old_a, 0.0)), Some((p, 0.0)))
                            }
                        };
                        let (old_date, new_date) = still(same_day);
                        let (old_hours, new_hours) = still(same_hours);
                        layer(engine, old_lines, old_a, 0.0, false, old_date, old_hours);
                        layer(
                            engine,
                            new_lines,
                            new_a,
                            (1.0 - p) * shift,
                            false,
                            new_date,
                            new_hours,
                        );
                        new_title.clone()
                    }
                }
            }
        };

        draw_header(
            engine,
            hwnd,
            state,
            &tokens,
            &scale,
            f,
            width,
            &title,
            offset > 0.5,
        );
        engine.target.EndDraw(None, None).is_ok()
    });

    match drawn {
        Some(true) => true,
        Some(false) => {
            // A lost target is recreated on the next paint.
            release();
            false
        }
        None => false,
    }
}

/// Whether two menus open on the same day, and with the same hours.
fn date_line_matches(old: &[Line], new: &[Line]) -> (bool, bool) {
    fn key(lines: &[Line]) -> Option<(&str, &str, &str, HoursStatus)> {
        lines.iter().find_map(|line| match line {
            Line::DateTime {
                iso,
                date,
                hours,
                hours_status,
                ..
            } => Some((iso.as_str(), date.as_str(), hours.as_str(), *hours_status)),
            _ => None,
        })
    }
    match (key(old), key(new)) {
        (Some(o), Some(n)) => (o.0 == n.0 && o.1 == n.1, o.2 == n.2 && o.3 == n.3),
        _ => (false, false),
    }
}

/// A thin overlay scroll indicator, as macOS and WinUI draw at rest.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_scroll_indicator(
    engine: &Engine,
    tokens: &Tokens,
    f: f32,
    width: f32,
    header_h: f32,
    height: f32,
    total: f32,
    offset: f32,
) {
    let viewport = height - header_h;
    if total <= viewport + 0.5 {
        return;
    }
    let Ok(brush) = engine
        .target
        .CreateSolidColorBrush(&d2d_color(tokens.text_tertiary, 0.6), None)
    else {
        return;
    };
    let track = viewport - 8.0 * f;
    let thumb = (track * viewport / total).max(24.0 * f);
    let max = total - viewport;
    let top = header_h + 4.0 * f + (track - thumb) * (offset / max).clamp(0.0, 1.0);
    let radius = 1.5 * f;
    engine.target.FillRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: width - 6.0 * f,
                top,
                right: width - 3.0 * f,
                bottom: top + thumb,
            },
            radiusX: radius,
            radiusY: radius,
        },
        &brush,
    );
}

unsafe fn draw_op(engine: &Engine, ink: &Ink, op: &Op, ox: f32, oy: f32, _f: f32) {
    let shift = |r: &D2D_RECT_F| D2D_RECT_F {
        left: r.left + ox,
        top: r.top + oy,
        right: r.right + ox,
        bottom: r.bottom + oy,
    };
    match op {
        Op::Round {
            rect,
            radius,
            fill,
            stroke,
        } => {
            let outer = shift(rect);
            match stroke {
                Some(stroke) => {
                    engine.target.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: outer,
                            radiusX: *radius,
                            radiusY: *radius,
                        },
                        ink.paint(*fill),
                    );
                    // A 1px edge on the half pixel, so it stays crisp.
                    engine.target.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: outer.left + 0.5,
                                top: outer.top + 0.5,
                                right: outer.right - 0.5,
                                bottom: outer.bottom - 0.5,
                            },
                            radiusX: radius - 0.5,
                            radiusY: radius - 0.5,
                        },
                        ink.paint(*stroke),
                        1.0,
                        None,
                    );
                }
                None => engine.target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: outer,
                        radiusX: *radius,
                        radiusY: *radius,
                    },
                    ink.paint(*fill),
                ),
            }
        }
        Op::Highlight(rect) => {
            engine.target.FillRectangle(&shift(rect), &ink.selection);
        }
        Op::Text { x, y, laid, role } => {
            engine.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: ox + x,
                    y: oy + y,
                },
                &laid.layout,
                ink.get(*role),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Header.
// ---------------------------------------------------------------------------

/// The header's buttons: previous and next together on the left, as in the
/// classic popup; refresh, the restaurant's website and settings on the right.
pub(super) fn header_buttons(width: i32, scale: &PopupScale) -> Vec<(HeaderButtonAction, RECT)> {
    let f = fluent_factor(scale);
    let size = scale.header_button_size;
    let pad = (HEADER_PAD_X * f).round() as i32;
    let gap = (HEADER_BUTTON_GAP * f).round() as i32;
    let top = (scale.header_height - size) / 2;
    let at = |left: i32| RECT {
        left,
        top,
        right: left + size,
        bottom: top + size,
    };
    let mut out = vec![
        (HeaderButtonAction::Prev, at(pad)),
        (HeaderButtonAction::Next, at(pad + size + gap)),
    ];
    let right = [
        HeaderButtonAction::Refresh,
        HeaderButtonAction::Website,
        HeaderButtonAction::Settings,
    ];
    let mut left = width - pad - right.len() as i32 * size - (right.len() as i32 - 1) * gap;
    for action in right {
        out.push((action, at(left)));
        left += size + gap;
    }
    out
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_header(
    engine: &mut Engine,
    hwnd: HWND,
    state: &AppState,
    tokens: &Tokens,
    scale: &PopupScale,
    f: f32,
    width: f32,
    title: &str,
    scrolled: bool,
) {
    let Some(ink) = ink(engine, tokens, 1.0) else {
        return;
    };
    let target = engine.target.clone();
    let brush = move |color: COLORREF| {
        target
            .CreateSolidColorBrush(&d2d_color(color, 1.0), None)
            .ok()
    };
    let header_h = scale.header_height as f32;
    // The content scrolls under the header, so the header has its own
    // surface; the divider shows only once something is under it.
    if let Some(surface) = brush(tokens.surface) {
        engine.target.FillRectangle(
            &D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: width,
                bottom: header_h,
            },
            &surface,
        );
    }
    let pressed = pressed_header_button(hwnd);
    let hovered = hovered_header_button(hwnd);
    let buttons = header_buttons(width as i32, scale);

    for (action, rect) in &buttons {
        let action = *action;
        let enabled = match action {
            HeaderButtonAction::Refresh => state.status != FetchStatus::Loading,
            HeaderButtonAction::Website => !state.restaurant_url.trim().is_empty(),
            _ => true,
        };
        let fill = if !enabled {
            None
        } else if pressed == Some(action) {
            Some(tokens.subtle_pressed)
        } else if hovered == Some(action) {
            Some(tokens.subtle_hover)
        } else {
            None
        };
        if let Some(fill) = fill.and_then(&brush) {
            let radius = 4.0 * f;
            engine.target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: rect.left as f32,
                        top: rect.top as f32,
                        right: rect.right as f32,
                        bottom: rect.bottom as f32,
                    },
                    radiusX: radius,
                    radiusY: radius,
                },
                &fill,
            );
        }
        let glyph = match action {
            HeaderButtonAction::Prev => win11::GLYPH_CHEVRON_LEFT,
            HeaderButtonAction::Next => win11::GLYPH_CHEVRON_RIGHT,
            HeaderButtonAction::Refresh => win11::GLYPH_REFRESH,
            HeaderButtonAction::Website => win11::GLYPH_OPEN_IN_NEW,
            HeaderButtonAction::Settings => win11::GLYPH_SETTINGS,
            HeaderButtonAction::Close => win11::GLYPH_CLOSE,
        };
        let size = (rect.bottom - rect.top) as f32;
        let icon = Style {
            size: 14.0,
            line: 14.0,
            ..ICON
        };
        let text = String::from_utf16_lossy(&[glyph]);
        if let Some(laid) = engine.layout(&text, icon, f, size) {
            let m = laid.metrics();
            let role = if !enabled {
                Role::Tertiary
            } else if pressed == Some(action) {
                Role::Secondary
            } else {
                Role::Accent
            };
            engine.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: (rect.left + rect.right) as f32 / 2.0 - m.width / 2.0,
                    y: (rect.top + rect.bottom) as f32 / 2.0 - m.height / 2.0,
                },
                &laid.layout,
                ink.get(role),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }

    // Name over an "n / N" counter, centred on the panel and trimmed with an
    // ellipsis before it reaches the buttons.
    let left_bound = buttons[1].1.right as f32 + 8.0 * f;
    let right_bound = buttons[2].1.left as f32 - 8.0 * f;
    let center = width / 2.0;
    let avail = 2.0 * (center - left_bound).min(right_bound - center);
    let restaurants = available_restaurants(&state.settings);
    let index = restaurants
        .iter()
        .position(|r| r.code == state.settings.restaurant_code)
        .unwrap_or(0);
    let counter = format!("{} / {}", index + 1, restaurants.len().max(1));
    let stack_h = (TITLE.line + 1.0 + CAPTION.line) * f;
    let top = (header_h - stack_h) / 2.0;
    // Dots under the name unless numbers were asked for: PipsPager, the
    // current one larger and stronger, each one a click target.
    let dots = header_marker_rects(width as i32, &state.settings, scale);
    if !dots.is_empty() {
        let button_center = (buttons[0].1.top + buttons[0].1.bottom) / 2;
        let rail_top = header_rail_top(width as i32, &state.settings, scale);
        if avail > 0.0 {
            if let Some(laid) = engine.layout(title, TITLE, f, avail) {
                laid.no_wrap();
                if let Ok(sign) = engine.dwrite.CreateEllipsisTrimmingSign(&laid.layout) {
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let _ = laid.layout.SetTrimming(&trimming, &sign);
                }
                let m = laid.metrics();
                let text_w = m.width.min(avail);
                let y = header_title_y(button_center, m.height.round() as i32, rail_top, scale);
                engine.target.DrawTextLayout(
                    D2D_POINT_2F {
                        x: center - text_w / 2.0 - m.left,
                        y: y as f32,
                    },
                    &laid.layout,
                    &ink.primary,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }
        for (idx, rect) in dots.iter().enumerate() {
            let (radius, brush) = if idx == index {
                (3.5 * f, &ink.primary)
            } else {
                (2.5 * f, &ink.tertiary)
            };
            engine.target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: (rect.left + rect.right) as f32 / 2.0,
                        y: (rect.top + rect.bottom) as f32 / 2.0,
                    },
                    radiusX: radius,
                    radiusY: radius,
                },
                brush,
            );
        }
    } else if avail > 0.0 {
        if let Some(laid) = engine.layout(title, TITLE, f, avail) {
            laid.no_wrap();
            if let Ok(sign) = engine.dwrite.CreateEllipsisTrimmingSign(&laid.layout) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = laid.layout.SetTrimming(&trimming, &sign);
            }
            let m = laid.metrics();
            let text_w = m.width.min(avail);
            engine.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: center - text_w / 2.0 - m.left,
                    y: top,
                },
                &laid.layout,
                &ink.primary,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        if let Some(laid) = engine.layout(&counter, CAPTION, f, avail) {
            let m = laid.metrics();
            engine.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: center - m.width / 2.0 - m.left,
                    y: top + (TITLE.line + 1.0) * f,
                },
                &laid.layout,
                &ink.secondary,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }

    if scrolled {
        if let Some(divider) = brush(tokens.divider) {
            engine.target.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: header_h - 1.0,
                    right: width,
                    bottom: header_h,
                },
                &divider,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_price_moves_to_its_own_column() {
        assert_eq!(
            split_heading("Paaruoka - 3,10 € / 6,20 €"),
            ("Paaruoka", Some("3,10 € / 6,20 €"))
        );
        assert_eq!(split_heading("Lounas"), ("Lounas", None));
        assert_eq!(split_heading("Kana - kasvis"), ("Kana - kasvis", None));
    }

    #[test]
    fn date_line_says_today_or_spells_the_day_out() {
        let wed = Date::from_calendar_date(2026, time::Month::December, 2).unwrap();
        assert_eq!(
            date_label("2026-12-02", "", Some(wed), "fi"),
            ("Tänään".to_string(), " ke 2.12.".to_string(), true)
        );
        assert_eq!(
            date_label("2026-12-02", "", Some(wed), "en"),
            ("Today".to_string(), " Wed 2 Dec".to_string(), true)
        );
        let next = wed.next_day();
        assert_eq!(
            date_label("2026-12-02", "", next, "fi").0,
            "keskiviikko 2. joulukuuta 2026"
        );
        assert!(!date_label("2026-12-02", "", next, "en").2);
        assert_eq!(date_label("", "2.12.2026", next, "en").0, "2.12.2026");
    }

    #[test]
    fn diets_drop_their_brackets_and_keep_highlights() {
        let segments = vec![
            ("(".to_string(), false),
            ("G".to_string(), true),
            (", L".to_string(), false),
            (")".to_string(), false),
        ];
        assert_eq!(diet_parts(&segments), ("G, L".to_string(), vec![(0, 1)]));
        assert_eq!(diet_parts(&[]), (String::new(), vec![]));
    }

    #[test]
    fn inline_diet_codes_are_found_but_ordinary_brackets_are_not() {
        let text = "Kanaa (L, G) ja riisiä (luomu)";
        assert_eq!(inline_diet_ranges(text), vec![(6, 12)]);
        assert_eq!(inline_diet_ranges("Tofu (VEG)"), vec![(5, 10)]);
        assert!(inline_diet_ranges("Keitto (2 dl)").is_empty());
    }
}
