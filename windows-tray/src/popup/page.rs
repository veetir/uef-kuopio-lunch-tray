//! The settings page and the first-time setup, drawn with the Fluent
//! renderer's engine in their own window.
//!
//! Both follow the mac app (`SettingsView.swift`, `SetupView.swift`): the
//! settings are grouped into sections of cards, as Windows 11's own Settings
//! app lays them out, and setup walks through the same steps as the mac,
//! with a first step that picks between the Fluent 2 look and the classic
//! one. Every look uses the same page, so it is always drawn in Fluent.
//!
//! The page is immediate mode: each paint lays the controls out, draws them
//! and returns where each clickable one is, and the window turns a click on
//! one of those into a [`PageAction`].

use super::fluent::{
    d2d_color, with_engine, Engine, Family, Laid, Style, BODY, BODY_STRONG, CAPTION, DETAIL, ICON,
    SMALL, SMALL_STRONG,
};
use super::theme::{lerp_color, rgb, theme_palette};
use super::win11::{self, Tokens};
use crate::favorites::FavoritesList;
use crate::settings::{LunchItemDisplayMode, Settings};
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Gdi::HDC;

/// The window's client size in design units.
pub const PAGE_WIDTH: f32 = 480.0;
pub const PAGE_HEIGHT: f32 = 620.0;
/// One mouse-wheel notch.
pub const PAGE_SCROLL_STEP: f32 = 60.0;
pub const SETUP_STEPS: usize = 9;
/// General (with About), Restaurants, Appearance, Menu, Highlights.
pub const SETTINGS_TABS: usize = 5;

const PAD: f32 = 24.0;
const CARD_PAD: f32 = 16.0;
const ROW_GAP: f32 = 4.0;
const SECTION_GAP: f32 = 28.0;
const SETUP_TOP_BAR: f32 = 52.0;
const SETUP_BOTTOM_BAR: f32 = 68.0;
const PAGE_TITLE: Style = Style {
    family: Family::Display,
    size: 20.0,
    line: 28.0,
    weight: 600,
};

const GLYPH_CHEVRON_LEFT: u16 = 0xE76B;
const GLYPH_CHEVRON_RIGHT: u16 = 0xE76C;
const GLYPH_OPEN_IN_NEW: u16 = 0xE8A7;
const GLYPH_CHECK: u16 = 0xE73E;
const GLYPH_CHEVRON_UP: u16 = 0xE70E;
const GLYPH_CHEVRON_DOWN: u16 = 0xE70D;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageKind {
    Settings,
    Setup,
}

/// Which prices setup shows: all of them, one group, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceChoice {
    All,
    Student,
    Staff,
    Guest,
    None,
}

impl PriceChoice {
    /// The choice the settings amount to, if they are one of them; a mix of
    /// two groups is not.
    pub fn of(s: &Settings) -> Option<Self> {
        if !s.show_prices {
            return Some(Self::None);
        }
        match (s.show_student_price, s.show_staff_price, s.show_guest_price) {
            (true, true, true) => Some(Self::All),
            (true, false, false) => Some(Self::Student),
            (false, true, false) => Some(Self::Staff),
            (false, false, true) => Some(Self::Guest),
            (false, false, false) => Some(Self::None),
            _ => None,
        }
    }

    pub fn apply(self, s: &mut Settings) {
        let (student, staff, guest) = match self {
            Self::None => {
                s.show_prices = false;
                return;
            }
            Self::All => (true, true, true),
            Self::Student => (true, false, false),
            Self::Staff => (false, true, false),
            Self::Guest => (false, false, true),
        };
        s.show_prices = true;
        s.show_student_price = student;
        s.show_staff_price = staff;
        s.show_guest_price = guest;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PageAction {
    Language(&'static str),
    ToggleStartup,
    RefreshMinutes(u32),
    RunSetup,
    /// Fluent 2 (true) or the classic look.
    Look(bool),
    Theme(String),
    Scale(&'static str),
    ToggleAnimations,
    IndexNumbers(bool),
    Layout(LunchItemDisplayMode),
    /// Opening hours as what they mean now (true) or as published.
    HoursAsStatus(bool),
    ToggleShowPrices,
    ToggleStudentPrice,
    ToggleStaffPrice,
    ToggleGuestPrice,
    TogglePriceGroupNames,
    SetAllergens(bool),
    ToggleHighlightG,
    ToggleHighlightVeg,
    ToggleHighlightL,
    /// Drops a saved favourite (false) or ingredient (true).
    RemoveSnippet(String, bool),
    AddIngredient(String),
    /// Starts typing a new favourite (false) or ingredient (true).
    StartInput(bool),
    /// Shows or hides a restaurant.
    ToggleRestaurant(String),
    /// Moves a restaurant up (-1) or down (+1) the list.
    MoveRestaurant(String, i32),
    Prices(PriceChoice),
    CheckForUpdates,
    SendFeedback,
    OpenDataFolder,
    ToggleLogging,
    Back,
    Next,
    Finish,
    /// Shows a Settings tab.
    Tab(usize),
}

/// Everything a paint needs that is not in the settings.
pub struct PageView<'a> {
    pub kind: PageKind,
    pub step: usize,
    /// Scrolled distance in pixels.
    pub scroll: f32,
    /// The cursor in client pixels, for hover states.
    pub mouse: Option<(i32, i32)>,
    pub settings: &'a Settings,
    pub startup_enabled: bool,
    pub restaurant_count: usize,
    /// Every restaurant in the user's order, with its display name and
    /// whether it is shown.
    pub restaurants: &'a [(String, String, bool)],
    /// What is being typed into the favourite (false) or ingredient (true)
    /// field, if one is open.
    pub input: Option<(bool, &'a str)>,
    pub custom_themes: &'a [String],
    pub version: &'a str,
    pub favorites: &'a FavoritesList,
}

/// Ingredients the setup and Settings offer, as on macOS.
const INGREDIENT_SUGGESTIONS_FI: [&str; 20] = [
    "tomaatti",
    "maito",
    "kananmuna",
    "vehnä",
    "soija",
    "seesami",
    "selleri",
    "sinappi",
    "pähkin",
    "kala",
    "katkarapu",
    "lupiini",
    "kerma",
    "juusto",
    "sieni",
    "sipuli",
    "chili",
    "kookos",
    "sianliha",
    "naudanliha",
];
const INGREDIENT_SUGGESTIONS_EN: [&str; 20] = [
    "tomato", "milk", "egg", "wheat", "soy", "sesame", "celery", "mustard", "nut", "fish",
    "shrimp", "lupin", "cream", "cheese", "mushroom", "onion", "chili", "coconut", "pork", "beef",
];

/// Chips for the saved ingredients (click removes) and then the
/// suggestions not saved yet (click adds).
fn ingredient_chips(v: &PageView, fi: bool) -> Vec<(String, bool, PageAction)> {
    let saved = &v.favorites.ingredient_snippets;
    let mut out: Vec<(String, bool, PageAction)> = saved
        .iter()
        .map(|s| {
            (
                format!("{s}  ✕"),
                true,
                PageAction::RemoveSnippet(s.clone(), true),
            )
        })
        .collect();
    out.push(input_chip(v, true, fi));
    let suggestions = if fi {
        INGREDIENT_SUGGESTIONS_FI
    } else {
        INGREDIENT_SUGGESTIONS_EN
    };
    for s in suggestions {
        if !saved.iter().any(|x| x.to_lowercase() == s) {
            out.push((
                format!("+ {s}"),
                false,
                PageAction::AddIngredient(s.to_string()),
            ));
        }
    }
    out
}

/// The chip to type a new entry into: "+ Type…" until clicked, then what
/// has been typed with a caret.
fn input_chip(v: &PageView, ingredient: bool, fi: bool) -> (String, bool, PageAction) {
    let editing = v.input.is_some_and(|(kind, _)| kind == ingredient);
    let label = match v.input {
        Some((_, text)) if editing => format!("{text}|"),
        _ if fi => "+ Kirjoita…".to_string(),
        _ => "+ Type…".to_string(),
    };
    (label, editing, PageAction::StartInput(ingredient))
}

pub struct PagePaint {
    /// Clickable areas in client pixels, topmost last.
    pub hits: Vec<(RECT, PageAction)>,
    /// How far the page can scroll, in pixels.
    pub scroll_max: f32,
}

/// The page's frame colour and its tokens, in the popup's forced light or
/// dark mode if it has one, otherwise the system's. As in Windows' own
/// apps, Settings puts its content on a layer inside a Mica frame; setup is
/// all frame.
fn page_colors(settings: &Settings, kind: PageKind) -> (COLORREF, Tokens) {
    let dark = match settings.theme.as_str() {
        win11::LIGHT | win11::DARK => win11::is_dark(&settings.theme),
        _ => win11::is_dark(win11::SYSTEM),
    };
    let frame = win11::mica(dark);
    let surface = match kind {
        PageKind::Settings => win11::layer(dark),
        PageKind::Setup => frame,
    };
    (frame, win11::tokens_on(dark, surface))
}

/// Whether the page is dark and its frame colour, for the title bar.
pub fn page_chrome(settings: &Settings) -> (bool, COLORREF) {
    let (frame, t) = page_colors(settings, PageKind::Setup);
    (t.dark, frame)
}

fn on_accent(t: &Tokens) -> COLORREF {
    if t.dark {
        rgb(0, 0, 0)
    } else {
        rgb(255, 255, 255)
    }
}

fn rf(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn contains(r: &D2D_RECT_F, (x, y): (f32, f32)) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

enum Control {
    Toggle { on: bool, action: PageAction },
    Segmented(Vec<(String, bool, PageAction)>),
    Chips(Vec<(String, bool, PageAction)>),
    Link { external: bool, action: PageAction },
}

/// The small previews inside setup's option cards.
#[derive(Clone, Copy)]
enum Example {
    Look { fluent: bool },
    Dish { labels: bool },
    Menu(LunchItemDisplayMode),
    Hours { status: bool },
}

struct Ctx<'e> {
    e: &'e mut Engine,
    t: Tokens,
    f: f32,
    width: f32,
    fi: bool,
    mouse: Option<(f32, f32)>,
    hits: Vec<(RECT, PageAction)>,
    clip_top: f32,
    clip_bottom: f32,
    /// The classic theme the look example shows.
    classic: String,
}

impl Ctx<'_> {
    fn u(&self, v: f32) -> f32 {
        v * self.f
    }

    fn tr<'s>(&self, en: &'s str, fi: &'s str) -> &'s str {
        if self.fi {
            fi
        } else {
            en
        }
    }

    fn brush(&self, color: COLORREF, alpha: f32) -> Option<ID2D1SolidColorBrush> {
        unsafe {
            self.e
                .target
                .CreateSolidColorBrush(&d2d_color(color, alpha), None)
                .ok()
        }
    }

    fn fill(&self, r: D2D_RECT_F, radius: f32, color: COLORREF, alpha: f32) {
        if let Some(b) = self.brush(color, alpha) {
            unsafe {
                self.e.target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &b,
                );
            }
        }
    }

    /// A 1 px edge on the half pixel inside `r`.
    fn stroke(&self, r: D2D_RECT_F, radius: f32, color: COLORREF, alpha: f32) {
        if let Some(b) = self.brush(color, alpha) {
            unsafe {
                self.e.target.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5),
                        radiusX: (radius - 0.5).max(0.0),
                        radiusY: (radius - 0.5).max(0.0),
                    },
                    &b,
                    1.0,
                    None,
                );
            }
        }
    }

    fn circle(&self, cx: f32, cy: f32, radius: f32, color: COLORREF, alpha: f32) {
        if let Some(b) = self.brush(color, alpha) {
            unsafe {
                self.e.target.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &b,
                );
            }
        }
    }

    fn ring(&self, cx: f32, cy: f32, radius: f32, color: COLORREF, alpha: f32) {
        if let Some(b) = self.brush(color, alpha) {
            unsafe {
                self.e.target.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: radius - 0.5,
                        radiusY: radius - 0.5,
                    },
                    &b,
                    1.0,
                    None,
                );
            }
        }
    }

    fn laid(&mut self, text: &str, style: Style, max_width: f32) -> Option<Laid> {
        self.e.layout(text, style, self.f, max_width)
    }

    fn draw(&self, laid: &Laid, x: f32, y: f32, color: COLORREF, alpha: f32) {
        if let Some(b) = self.brush(color, alpha) {
            unsafe {
                self.e.target.DrawTextLayout(
                    D2D_POINT_2F { x, y },
                    &laid.layout,
                    &b,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }
    }

    /// Draws wrapped text and returns its height.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        text: &str,
        style: Style,
        x: f32,
        y: f32,
        max_width: f32,
        color: COLORREF,
        alpha: f32,
    ) -> f32 {
        match self.laid(text, style, max_width) {
            Some(laid) => {
                self.draw(&laid, x, y, color, alpha);
                laid.height()
            }
            None => self.u(style.line),
        }
    }

    fn text_height(&mut self, text: &str, style: Style, max_width: f32) -> f32 {
        self.laid(text, style, max_width)
            .map(|l| l.height())
            .unwrap_or(self.u(style.line))
    }

    fn text_width(&mut self, text: &str, style: Style) -> f32 {
        self.laid(text, style, 1.0e5)
            .map(|l| {
                l.no_wrap();
                l.metrics().width
            })
            .unwrap_or(0.0)
    }

    /// Draws `text` centred on (cx, cy) on one line.
    fn centered(&mut self, text: &str, style: Style, cx: f32, cy: f32, color: COLORREF, a: f32) {
        if let Some(laid) = self.laid(text, style, 1.0e5) {
            laid.no_wrap();
            let m = laid.metrics();
            self.draw(
                &laid,
                cx - m.width / 2.0 - m.left,
                cy - m.height / 2.0,
                color,
                a,
            );
        }
    }

    fn glyph(&mut self, code: u16, size: f32, cx: f32, cy: f32, color: COLORREF, alpha: f32) {
        let style = Style {
            size,
            line: size,
            ..ICON
        };
        let text = String::from_utf16_lossy(&[code]);
        self.centered(&text, style, cx, cy, color, alpha);
    }

    /// Records a clickable area and says whether the cursor is over it.
    fn hit(&mut self, r: D2D_RECT_F, action: PageAction) -> bool {
        if r.bottom <= self.clip_top || r.top >= self.clip_bottom {
            return false;
        }
        let clipped = rf(
            r.left,
            r.top.max(self.clip_top),
            r.right,
            r.bottom.min(self.clip_bottom),
        );
        self.hits.push((
            RECT {
                left: clipped.left.round() as i32,
                top: clipped.top.round() as i32,
                right: clipped.right.round() as i32,
                bottom: clipped.bottom.round() as i32,
            },
            action,
        ));
        self.mouse.is_some_and(|m| contains(&clipped, m))
    }

    fn hover_of(&self, base: COLORREF) -> COLORREF {
        lerp_color(base, self.t.text_primary, 0.045)
    }

    /// The fill behind segmented controls and chips.
    fn well(&self) -> COLORREF {
        lerp_color(self.t.card, self.t.text_primary, 0.06)
    }

    // -----------------------------------------------------------------------
    // Settings page pieces.
    // -----------------------------------------------------------------------

    fn section(&mut self, y: f32, title: &str) -> f32 {
        let x = self.u(PAD + 2.0);
        let w = self.width - 2.0 * x;
        let h = self.text(title, BODY_STRONG, x, y, w, self.t.text_primary, 1.0);
        y + h + self.u(8.0)
    }

    fn footer(&mut self, y: f32, text: &str) -> f32 {
        let x = self.u(PAD + 2.0);
        let w = self.width - 2.0 * x;
        let h = self.text(
            text,
            DETAIL,
            x,
            y + self.u(2.0),
            w,
            self.t.text_secondary,
            1.0,
        );
        y + h + self.u(6.0)
    }

    fn segment_widths(&mut self, options: &[(String, bool, PageAction)]) -> Vec<f32> {
        options
            .iter()
            .map(|(label, _, _)| self.text_width(label, SMALL) + self.u(28.0))
            .collect()
    }

    /// Lays chips out in rows; returns each chip's rect relative to (0, 0)
    /// and the total height.
    fn chip_layout(&mut self, labels: &[&str], width: f32) -> (Vec<D2D_RECT_F>, f32) {
        let h = self.u(30.0);
        let gap = self.u(6.0);
        let mut out = Vec::new();
        let (mut x, mut y) = (0.0, 0.0);
        for label in labels {
            let w = self.text_width(label, SMALL) + self.u(26.0);
            if x > 0.0 && x + w > width {
                x = 0.0;
                y += h + gap;
            }
            out.push(rf(x, y, x + w, y + h));
            x += w + gap;
        }
        let total = if out.is_empty() { 0.0 } else { y + h };
        (out, total)
    }

    fn toggle_label(&self, on: bool) -> &'static str {
        match (on, self.fi) {
            (true, true) => "Päällä",
            (true, false) => "On",
            (false, true) => "Pois",
            (false, false) => "Off",
        }
    }

    /// One settings card: a label, an optional description and a control.
    fn row(
        &mut self,
        y: f32,
        label: &str,
        desc: Option<&str>,
        enabled: bool,
        control: Control,
    ) -> f32 {
        let f = self.f;
        let x = self.u(PAD);
        let w = self.width - 2.0 * x;
        let inner = CARD_PAD * f;
        let alpha = if enabled { 1.0 } else { 0.45 };
        let toggle_text_w = {
            let a = self.text_width(self.toggle_label(true), BODY);
            let b = self.text_width(self.toggle_label(false), BODY);
            a.max(b)
        };
        let (control_w, segments) = match &control {
            Control::Toggle { .. } => (toggle_text_w + 12.0 * f + 40.0 * f, Vec::new()),
            Control::Segmented(options) => {
                let widths = self.segment_widths(options);
                (widths.iter().sum::<f32>(), widths)
            }
            Control::Chips(_) => (0.0, Vec::new()),
            Control::Link { .. } => (16.0 * f, Vec::new()),
        };
        let beside = w - 2.0 * inner - control_w - 16.0 * f;
        let label_natural = self.text_width(label, BODY);
        let stacked = match &control {
            Control::Chips(_) => true,
            Control::Segmented(_) => label_natural > beside,
            _ => false,
        };
        let label_w = if stacked { w - 2.0 * inner } else { beside };
        let label_h = self.text_height(label, BODY, label_w);
        let desc_h = desc
            .map(|d| self.u(2.0) + self.text_height(d, DETAIL, label_w))
            .unwrap_or(0.0);
        let block = label_h + desc_h;

        let chip_labels: Vec<String> = match &control {
            Control::Chips(options) => options.iter().map(|(l, _, _)| l.clone()).collect(),
            _ => Vec::new(),
        };
        let chip_refs: Vec<&str> = chip_labels.iter().map(String::as_str).collect();
        let (chips, chips_h) = self.chip_layout(&chip_refs, w - 2.0 * inner);
        let control_h = match &control {
            Control::Segmented(_) => 32.0 * f,
            Control::Chips(_) => chips_h,
            _ => 0.0,
        };
        let card_h = if stacked {
            14.0 * f + block + 12.0 * f + control_h + 14.0 * f
        } else {
            (block + 24.0 * f).max(56.0 * f)
        };
        let card = rf(x, y, x + w, y + card_h);

        // A toggle or a link is a click anywhere on its card.
        let whole = match &control {
            Control::Toggle { action, .. } | Control::Link { action, .. } if enabled => {
                Some(action.clone())
            }
            _ => None,
        };
        let hovered = whole.map(|a| self.hit(card, a)).unwrap_or(false);
        let fill = if hovered {
            self.hover_of(self.t.card)
        } else {
            self.t.card
        };
        let radius = 6.0 * f;
        self.fill(card, radius, fill, 1.0);
        self.stroke(card, radius, self.t.card_stroke, 1.0);

        let text_top = if stacked {
            y + 14.0 * f
        } else {
            y + (card_h - block) / 2.0
        };
        self.text(
            label,
            BODY,
            x + inner,
            text_top,
            label_w,
            self.t.text_primary,
            alpha,
        );
        if let Some(d) = desc {
            self.text(
                d,
                DETAIL,
                x + inner,
                text_top + label_h + 2.0 * f,
                label_w,
                self.t.text_secondary,
                alpha,
            );
        }

        let right = x + w - inner;
        let cy = y + card_h / 2.0;
        match control {
            Control::Toggle { on, .. } => {
                let tx = right - 40.0 * f;
                self.switch(tx, cy, on, hovered, alpha);
                let label = self.toggle_label(on);
                if let Some(laid) = self.laid(label, BODY, 1.0e5) {
                    laid.no_wrap();
                    let m = laid.metrics();
                    self.draw(
                        &laid,
                        tx - 12.0 * f - m.width,
                        cy - m.height / 2.0,
                        self.t.text_primary,
                        alpha,
                    );
                }
            }
            Control::Segmented(options) => {
                let (sx, sy) = if stacked {
                    (x + inner, text_top + block + 12.0 * f)
                } else {
                    (right - control_w, cy - 16.0 * f)
                };
                self.segmented(sx, sy, &options, &segments, enabled);
            }
            Control::Chips(options) => {
                let ox = x + inner;
                let oy = text_top + block + 12.0 * f;
                for ((label, selected, action), r) in options.into_iter().zip(chips) {
                    let r = rf(r.left + ox, r.top + oy, r.right + ox, r.bottom + oy);
                    self.chip(r, &label, selected, action, enabled);
                }
            }
            Control::Link { external, .. } => {
                let (glyph, size) = if external {
                    (GLYPH_OPEN_IN_NEW, 13.0)
                } else {
                    (GLYPH_CHEVRON_RIGHT, 11.0)
                };
                self.glyph(
                    glyph,
                    size,
                    right - 8.0 * f,
                    cy,
                    self.t.text_secondary,
                    alpha,
                );
            }
        }
        y + card_h + ROW_GAP * f
    }

    /// A Fluent toggle switch, 40 x 20, its left edge at `x`.
    fn switch(&mut self, x: f32, cy: f32, on: bool, hovered: bool, alpha: f32) {
        let f = self.f;
        let track = rf(x, cy - 10.0 * f, x + 40.0 * f, cy + 10.0 * f);
        let knob_r = if hovered { 7.0 } else { 6.0 } * f;
        if on {
            let fill = if hovered {
                lerp_color(self.t.accent_fill, self.t.text_primary, 0.1)
            } else {
                self.t.accent_fill
            };
            self.fill(track, 10.0 * f, fill, alpha);
            self.circle(x + 30.0 * f, cy, knob_r, on_accent(&self.t), alpha);
        } else {
            if hovered {
                self.fill(track, 10.0 * f, self.well(), alpha);
            }
            self.stroke(track, 10.0 * f, self.t.text_secondary, alpha);
            self.circle(x + 10.0 * f, cy, knob_r, self.t.text_secondary, alpha);
        }
    }

    fn segmented(
        &mut self,
        x: f32,
        y: f32,
        options: &[(String, bool, PageAction)],
        widths: &[f32],
        enabled: bool,
    ) {
        let f = self.f;
        let h = 32.0 * f;
        let total: f32 = widths.iter().sum();
        let alpha = if enabled { 1.0 } else { 0.45 };
        let well = self.well();
        self.fill(rf(x, y, x + total, y + h), 6.0 * f, well, alpha);
        self.stroke(
            rf(x, y, x + total, y + h),
            6.0 * f,
            self.t.card_stroke,
            alpha,
        );
        let mut cx = x;
        for ((label, selected, action), w) in options.iter().zip(widths) {
            let r = rf(cx, y, cx + w, y + h);
            let hovered = enabled && self.hit(r, action.clone());
            let inset = rf(
                r.left + 3.0 * f,
                r.top + 3.0 * f,
                r.right - 3.0 * f,
                r.bottom - 3.0 * f,
            );
            let ink = if *selected {
                self.fill(inset, 4.0 * f, self.t.accent_fill, alpha);
                on_accent(&self.t)
            } else {
                if hovered {
                    self.fill(
                        inset,
                        4.0 * f,
                        lerp_color(well, self.t.text_primary, 0.07),
                        1.0,
                    );
                }
                self.t.text_primary
            };
            self.centered(label, SMALL, cx + w / 2.0, y + h / 2.0, ink, alpha);
            cx += w;
        }
    }

    fn chip(&mut self, r: D2D_RECT_F, label: &str, selected: bool, action: PageAction, on: bool) {
        let alpha = if on { 1.0 } else { 0.45 };
        let hovered = on && self.hit(r, action);
        let radius = (r.bottom - r.top) / 2.0;
        let ink = if selected {
            let fill = if hovered {
                lerp_color(self.t.accent_fill, self.t.text_primary, 0.1)
            } else {
                self.t.accent_fill
            };
            self.fill(r, radius, fill, alpha);
            on_accent(&self.t)
        } else {
            let well = self.well();
            let fill = if hovered {
                lerp_color(well, self.t.text_primary, 0.07)
            } else {
                well
            };
            self.fill(r, radius, fill, alpha);
            self.stroke(r, radius, self.t.card_stroke, alpha);
            self.t.text_primary
        };
        self.centered(
            label,
            SMALL,
            (r.left + r.right) / 2.0,
            (r.top + r.bottom) / 2.0,
            ink,
            alpha,
        );
    }

    /// The restaurants as one card: a checkbox to show or hide each, the
    /// number key it gets, and arrows to move it.
    fn restaurant_list(&mut self, y: f32, items: &[(String, String, bool)]) -> f32 {
        let f = self.f;
        let x = self.u(PAD);
        let w = self.width - 2.0 * x;
        let line_h = 40.0 * f;
        let card = rf(x, y, x + w, y + line_h * items.len() as f32);
        self.fill(card, 6.0 * f, self.t.card, 1.0);
        self.stroke(card, 6.0 * f, self.t.card_stroke, 1.0);
        let shown_total = items.iter().filter(|i| i.2).count();
        let mut shown_index = 0;
        for (i, (code, name, shown)) in items.iter().enumerate() {
            let top = y + line_h * i as f32;
            let cy = top + line_h / 2.0;
            let line = rf(x + 1.0, top + 1.0, x + w - 1.0, top + line_h - 1.0);
            // The last shown one can't be hidden.
            let can_toggle = !*shown || shown_total > 1;
            let hovered = can_toggle && self.hit(line, PageAction::ToggleRestaurant(code.clone()));
            if hovered {
                self.fill(line, 5.0 * f, self.hover_of(self.t.card), 1.0);
            }
            if i > 0 {
                self.fill(
                    rf(x + 12.0 * f, top, x + w - 12.0 * f, top + 1.0),
                    0.0,
                    self.t.divider,
                    1.0,
                );
            }
            let bx = x + 12.0 * f + 9.0 * f;
            let b = rf(bx - 9.0 * f, cy - 9.0 * f, bx + 9.0 * f, cy + 9.0 * f);
            let box_alpha = if can_toggle { 1.0 } else { 0.5 };
            if *shown {
                self.fill(b, 4.0 * f, self.t.accent_fill, box_alpha);
                self.glyph(GLYPH_CHECK, 12.0, bx, cy, on_accent(&self.t), box_alpha);
            } else {
                self.stroke(b, 4.0 * f, self.t.text_secondary, 1.0);
            }
            // The number key, for the first ten shown.
            let key = if *shown && shown_index < crate::restaurant::SHORTCUT_SLOTS {
                Some(((shown_index + 1) % 10).to_string())
            } else {
                None
            };
            if *shown {
                shown_index += 1;
            }
            let kx = bx + 9.0 * f + 18.0 * f;
            if let Some(k) = key {
                self.centered(&k, SMALL, kx, cy, self.t.text_secondary, 1.0);
            }
            let name_x = kx + 16.0 * f;
            let arrows_w = 2.0 * 32.0 * f + 8.0 * f;
            let name_w = (x + w - arrows_w) - name_x;
            if let Some(laid) = self.laid(name, BODY, name_w) {
                laid.no_wrap();
                let m = laid.metrics();
                let alpha = if *shown { 1.0 } else { 0.55 };
                self.draw(
                    &laid,
                    name_x,
                    cy - m.height / 2.0,
                    self.t.text_primary,
                    alpha,
                );
            }
            // Arrows on top of the line's own hit area.
            for (n, (glyph, delta)) in [(GLYPH_CHEVRON_UP, -1), (GLYPH_CHEVRON_DOWN, 1)]
                .into_iter()
                .enumerate()
            {
                let possible = (delta < 0 && i > 0) || (delta > 0 && i + 1 < items.len());
                let right = x + w - 6.0 * f - (1 - n) as f32 * 32.0 * f;
                let r = rf(right - 30.0 * f, cy - 14.0 * f, right, cy + 14.0 * f);
                let alpha = if possible { 1.0 } else { 0.25 };
                if possible && self.hit(r, PageAction::MoveRestaurant(code.clone(), delta)) {
                    self.fill(r, 4.0 * f, self.t.subtle_hover, 1.0);
                }
                let cx = (r.left + r.right) / 2.0;
                self.glyph(glyph, 11.0, cx, cy, self.t.text_secondary, alpha);
            }
        }
        card.bottom + ROW_GAP * f
    }

    // -----------------------------------------------------------------------
    // Setup pieces.
    // -----------------------------------------------------------------------

    /// The step's heading and an optional line under it.
    fn heading(&mut self, y: f32, title: &str, subtitle: Option<&str>) -> f32 {
        let x = self.u(PAD);
        let w = self.width - 2.0 * x;
        let mut y = y + self.text(title, PAGE_TITLE, x, y, w, self.t.text_primary, 1.0);
        if let Some(sub) = subtitle {
            y += self.u(4.0);
            y += self.text(sub, SMALL, x, y, w, self.t.text_secondary, 1.0);
        }
        y + self.u(16.0)
    }

    /// One of setup's choices, like the mac's `OptionCard`: a title, a line
    /// under it, a radio (or, for `check`, a checkbox) and an example.
    #[allow(clippy::too_many_arguments)]
    fn option_card(
        &mut self,
        y: f32,
        title: &str,
        caption: Option<&str>,
        selected: bool,
        check: bool,
        example: Option<Example>,
        action: PageAction,
    ) -> f32 {
        let f = self.f;
        let x = self.u(PAD);
        let w = self.width - 2.0 * x;
        let pad = 12.0 * f;
        let text_w = w - 2.0 * pad - 32.0 * f;
        let title_h = self.text_height(title, BODY_STRONG, text_w);
        let caption_h = caption
            .map(|c| f + self.text_height(c, CAPTION, text_w))
            .unwrap_or(0.0);
        let ex_w = w - 2.0 * pad;
        let ex_h = example
            .map(|ex| 10.0 * f + self.example(ex, 0.0, 0.0, ex_w, false))
            .unwrap_or(0.0);
        let h = pad + title_h + caption_h + ex_h + pad;
        let card = rf(x, y, x + w, y + h);
        let hovered = self.hit(card, action);
        let radius = 8.0 * f;
        if selected {
            self.fill(card, radius, self.t.card, 1.0);
            let alpha = if self.t.dark { 0.20 } else { 0.12 };
            self.fill(card, radius, self.t.accent_fill, alpha);
            self.stroke(card, radius, self.t.accent_fill, 0.6);
        } else {
            let fill = if hovered {
                self.hover_of(self.t.card)
            } else {
                self.t.card
            };
            self.fill(card, radius, fill, 1.0);
            self.stroke(card, radius, self.t.card_stroke, 1.0);
        }
        self.text(
            title,
            BODY_STRONG,
            x + pad,
            y + pad,
            text_w,
            self.t.text_primary,
            1.0,
        );
        if let Some(c) = caption {
            self.text(
                c,
                CAPTION,
                x + pad,
                y + pad + title_h + f,
                text_w,
                self.t.text_secondary,
                1.0,
            );
        }
        // The indicator, centred on the title's first line.
        let cx = x + w - pad - 10.0 * f;
        let cy = y + pad + BODY_STRONG.line * f / 2.0;
        if check {
            let b = rf(cx - 9.0 * f, cy - 9.0 * f, cx + 9.0 * f, cy + 9.0 * f);
            if selected {
                self.fill(b, 4.0 * f, self.t.accent_fill, 1.0);
                self.glyph(GLYPH_CHECK, 12.0, cx, cy, on_accent(&self.t), 1.0);
            } else {
                self.stroke(b, 4.0 * f, self.t.text_secondary, 1.0);
            }
        } else if selected {
            self.circle(cx, cy, 10.0 * f, self.t.accent_fill, 1.0);
            self.circle(cx, cy, 4.0 * f, on_accent(&self.t), 1.0);
        } else {
            self.ring(cx, cy, 10.0 * f, self.t.text_secondary, 1.0);
        }
        if let Some(ex) = example {
            let ey = y + pad + title_h + caption_h + 10.0 * f;
            self.example(ex, x + pad, ey, ex_w, true);
        }
        y + h + 8.0 * f
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        text: &str,
        style: Style,
        x: f32,
        y: f32,
        w: f32,
        c: COLORREF,
        a: f32,
        draw: bool,
    ) -> f32 {
        let laid = self.laid(text, style, w);
        match laid {
            Some(laid) => {
                laid.no_wrap();
                if draw {
                    self.draw(&laid, x, y, c, a);
                }
                laid.height()
            }
            None => self.u(style.line),
        }
    }

    /// Draws (or with `draw` false, only measures) an example; returns its
    /// height including its padding.
    fn example(&mut self, ex: Example, x: f32, y: f32, w: f32, draw: bool) -> f32 {
        let f = self.f;
        let pad = 10.0 * f;
        let fi = self.fi;
        let tr = |en: &'static str, fi_s: &'static str| if fi { fi_s } else { en };
        let iw = w - 2.0 * pad;
        let (ix, iy) = (x + pad, y + pad);
        let t = self.t;
        // The box: a subtle well, or for the classic look the classic theme's
        // own background.
        let classic = match ex {
            Example::Look { fluent: false } => Some(theme_palette(&self.classic_theme())),
            _ => None,
        };
        let body_h;
        match ex {
            Example::Look { fluent: true } => {
                let mut h = 0.0;
                let mut yy = iy;
                // Measure first so the box can be drawn under the text.
                let rows = [
                    (
                        tr("Today Wed 2 Dec", "Tänään ke 2.12."),
                        SMALL_STRONG,
                        t.text_primary,
                    ),
                    ("2,95 €", BODY_STRONG, t.text_primary),
                    (tr("Chickpea stew", "Kikhernepataa"), BODY, t.text_primary),
                    (
                        tr("Vegetarian lunch", "Kasvislounas"),
                        DETAIL,
                        t.text_secondary,
                    ),
                ];
                for (i, (text, style, _)) in rows.iter().enumerate() {
                    h += self.line(text, *style, ix, yy, iw, t.text_primary, 1.0, false);
                    if i == 0 {
                        h += 6.0 * f;
                    }
                }
                body_h = h;
                if draw {
                    let r = rf(x, y, x + w, y + body_h + 2.0 * pad);
                    self.fill(r, 6.0 * f, t.surface, 1.0);
                    self.stroke(r, 6.0 * f, t.card_stroke, 1.0);
                    for (i, (text, style, color)) in rows.iter().enumerate() {
                        yy += self.line(text, *style, ix, yy, iw, *color, 1.0, true);
                        if i == 0 {
                            yy += 6.0 * f;
                        }
                    }
                }
            }
            Example::Look { fluent: false } => {
                let p = classic.unwrap();
                let mono = |size: f32, weight: i32| Style {
                    family: Family::Mono,
                    size,
                    line: size + 5.0,
                    weight,
                };
                let rows = [
                    (
                        tr("Vegetarian lunch 2,95 €", "Kasvislounas 2,95 €"),
                        mono(13.0, 700),
                        p.heading_color,
                    ),
                    (
                        tr("\u{25B8} Chickpea stew", "\u{25B8} Kikhernepataa"),
                        mono(13.0, 400),
                        p.body_text_color,
                    ),
                    (
                        tr("\u{25B8} Rice (G, L)", "\u{25B8} Riisi (G, L)"),
                        mono(13.0, 400),
                        p.body_text_color,
                    ),
                ];
                let mut h = 0.0;
                for (text, style, _) in &rows {
                    h += self.line(text, *style, ix, iy, iw, t.text_primary, 1.0, false);
                }
                body_h = h;
                if draw {
                    let r = rf(x, y, x + w, y + body_h + 2.0 * pad);
                    self.fill(r, 2.0 * f, p.bg_color, 1.0);
                    let mut yy = iy;
                    for (text, style, color) in &rows {
                        yy += self.line(text, *style, ix, yy, iw, *color, 1.0, true);
                    }
                }
            }
            Example::Dish { labels } => {
                let rows = [
                    (
                        tr("Chicken curry", "Broilericurrya"),
                        SMALL,
                        t.text_primary,
                        1.0,
                    ),
                    (
                        "L, G, M",
                        DETAIL,
                        t.text_secondary,
                        if labels { 1.0 } else { 0.0 },
                    ),
                ];
                body_h = self.well_rows(&rows, x, y, w, pad, draw);
            }
            Example::Hours { status } => {
                let rows: Vec<(&str, Style, COLORREF, f32)> = if status {
                    vec![
                        (
                            tr("Opens 10:30", "Avautuu 10:30"),
                            SMALL_STRONG,
                            t.text_primary,
                            1.0,
                        ),
                        (
                            tr("Open until 14:00", "Auki 14:00 asti"),
                            SMALL_STRONG,
                            t.text_primary,
                            1.0,
                        ),
                        (
                            tr("Closes in 12 min", "Sulkeutuu 12 min"),
                            SMALL_STRONG,
                            t.text_primary,
                            1.0,
                        ),
                        (
                            tr("Closed", "Suljettu"),
                            SMALL_STRONG,
                            t.text_secondary,
                            1.0,
                        ),
                    ]
                } else {
                    vec![("10:30–14:00", SMALL_STRONG, t.text_primary, 1.0)]
                };
                body_h = self.well_rows(&rows, x, y, w, pad, draw);
            }
            Example::Menu(mode) => {
                let price = "2,95 €";
                let dish = tr("Chickpea stew", "Kikhernepataa");
                let group = tr("Vegetarian lunch", "Kasvislounas");
                let classic_head = format!("{group} {price}");
                let classic_dish = format!("\u{25B8} {dish}");
                let rows: Vec<(&str, Style, COLORREF, f32)> = match mode {
                    LunchItemDisplayMode::Classic => vec![
                        (classic_head.as_str(), SMALL_STRONG, t.text_primary, 1.0),
                        (classic_dish.as_str(), SMALL, t.text_primary, 1.0),
                    ],
                    LunchItemDisplayMode::Standard => vec![
                        (price, BODY_STRONG, t.text_primary, 1.0),
                        (dish, BODY, t.text_primary, 1.0),
                        (group, DETAIL, t.text_secondary, 1.0),
                    ],
                    LunchItemDisplayMode::Compact => vec![
                        (price, SMALL_STRONG, t.text_primary, 1.0),
                        (dish, SMALL, t.text_primary, 1.0),
                    ],
                };
                body_h = self.well_rows(&rows, x, y, w, pad, draw);
            }
        }
        body_h + 2.0 * pad
    }

    /// Rows of text in a subtle well; returns the rows' height.
    fn well_rows(
        &mut self,
        rows: &[(&str, Style, COLORREF, f32)],
        x: f32,
        y: f32,
        w: f32,
        pad: f32,
        draw: bool,
    ) -> f32 {
        let iw = w - 2.0 * pad;
        let gap = 2.0 * self.f;
        let mut h = 0.0;
        for (i, (text, style, _, _)) in rows.iter().enumerate() {
            h += self.line(text, *style, 0.0, 0.0, iw, self.t.text_primary, 1.0, false);
            if i + 1 < rows.len() {
                h += gap;
            }
        }
        if draw {
            let well = lerp_color(self.t.card, self.t.text_primary, 0.04);
            self.fill(rf(x, y, x + w, y + h + 2.0 * pad), 6.0 * self.f, well, 1.0);
            let mut yy = y + pad;
            for (text, style, color, alpha) in rows {
                yy += self.line(text, *style, x + pad, yy, iw, *color, *alpha, true) + gap;
            }
        }
        h
    }

    fn classic_theme(&self) -> String {
        self.classic.clone()
    }

    fn keycap(&mut self, x: f32, cy: f32, key: &str) -> f32 {
        let f = self.f;
        let w = (self.text_width(key, SMALL_STRONG) + 12.0 * f).max(26.0 * f);
        let r = rf(x, cy - 12.0 * f, x + w, cy + 12.0 * f);
        self.fill(r, 5.0 * f, self.well(), 1.0);
        self.stroke(r, 5.0 * f, self.t.text_secondary, 0.35);
        self.centered(key, SMALL_STRONG, x + w / 2.0, cy, self.t.text_primary, 1.0);
        w
    }
}

/// The classic theme the look example shows: the current one when the popup
/// is classic, otherwise the default.
fn classic_preview_theme(settings: &Settings) -> String {
    if win11::is_windows11(&settings.theme) {
        "dark".to_string()
    } else {
        settings.theme.clone()
    }
}

/// The classic themes go by their English names in both languages.
pub fn retro_theme_label(theme: &str) -> String {
    match theme {
        "light" => "Light",
        "dark" => "Dark",
        "blue" => "Blue",
        "green" => "Green",
        "amber" => "Amber",
        "teletext1" => "Teletext 1",
        "teletext2" => "Teletext 2",
        "grandpa" => "Grandpa",
        "grandma" => "Grandma",
        other => other,
    }
    .to_string()
}

fn settings_content(c: &mut Ctx, v: &PageView, top: f32) -> f32 {
    let s = v.settings;
    let f = c.f;
    let fluent = win11::is_windows11(&s.theme);
    let mut y = top;
    let tab = v.step.min(SETTINGS_TABS - 1);

    // General.
    if tab == 0 {
        let label = c.tr("Language", "Kieli").to_string();
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Segmented(vec![
                (
                    "Suomi".into(),
                    s.language == "fi",
                    PageAction::Language("fi"),
                ),
                (
                    "English".into(),
                    s.language != "fi",
                    PageAction::Language("en"),
                ),
            ]),
        );
        let label = c
            .tr("Start with Windows", "Käynnistä Windowsin mukana")
            .to_string();
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Toggle {
                on: v.startup_enabled,
                action: PageAction::ToggleStartup,
            },
        );
        let label = c
            .tr("Refresh automatically", "Päivitä automaattisesti")
            .to_string();
        let refresh = [
            (c.tr("Off", "Ei"), 0),
            ("1 h", 60),
            ("4 h", 240),
            (c.tr("Daily", "Päivittäin"), 1440),
        ];
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Segmented(
                refresh
                    .iter()
                    .map(|(l, m)| {
                        (
                            l.to_string(),
                            s.refresh_minutes == *m,
                            PageAction::RefreshMinutes(*m),
                        )
                    })
                    .collect(),
            ),
        );
        let label = c
            .tr(
                "Run first-time setup again",
                "Käy käyttöönotto uudelleen läpi",
            )
            .to_string();
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Link {
                external: false,
                action: PageAction::RunSetup,
            },
        );
    }

    // Restaurants.
    if tab == 1 {
        y = c.restaurant_list(y, v.restaurants);
        let note = c
        .tr(
            "Number keys 1–9 and 0 go to the first ten shown, in this order. New restaurants appear here when the menu service adds them.",
            "Numeronäppäimet 1–9 ja 0 vievät kymmeneen ensimmäiseen näytettävään tässä järjestyksessä. Uudet ravintolat ilmestyvät tänne, kun ruokalistapalvelu lisää ne.",
        )
        .to_string();
        y = c.footer(y - ROW_GAP * f + 2.0 * f, &note);
    }

    // Appearance.
    if tab == 2 {
        let label = c.tr("Look", "Tyyli").to_string();
        let desc = if fluent {
            c.tr("Matches Windows 11", "Kuten Windows 11")
        } else {
            c.tr("The original retro look", "Alkuperäinen retroulkoasu")
        }
        .to_string();
        let classic_label = c.tr("Classic", "Klassinen").to_string();
        y = c.row(
            y,
            &label,
            Some(&desc),
            true,
            Control::Segmented(vec![
                ("Fluent 2".into(), fluent, PageAction::Look(true)),
                (classic_label, !fluent, PageAction::Look(false)),
            ]),
        );
        if fluent {
            let label = c.tr("Colours", "Värit").to_string();
            let modes = [
                (c.tr("System", "Järjestelmä"), win11::SYSTEM),
                (c.tr("Light", "Vaalea"), win11::LIGHT),
                (c.tr("Dark", "Tumma"), win11::DARK),
            ];
            y = c.row(
                y,
                &label,
                None,
                true,
                Control::Segmented(
                    modes
                        .iter()
                        .map(|(l, theme)| {
                            (
                                l.to_string(),
                                s.theme == *theme,
                                PageAction::Theme(theme.to_string()),
                            )
                        })
                        .collect(),
                ),
            );
        } else {
            let label = c.tr("Theme", "Teema").to_string();
            let mut options: Vec<(String, bool, PageAction)> = super::BUILT_IN_THEMES
                .iter()
                .filter(|t| !win11::is_windows11(t))
                .map(|t| {
                    (
                        retro_theme_label(t),
                        s.theme == *t,
                        PageAction::Theme(t.to_string()),
                    )
                })
                .collect();
            options.extend(
                v.custom_themes
                    .iter()
                    .map(|t| (t.clone(), &s.theme == t, PageAction::Theme(t.clone()))),
            );
            y = c.row(y, &label, None, true, Control::Chips(options));
        }
        // Dots by default in both looks; numbers only when asked for here.
        let label = c
            .tr("Restaurant numbers", "Ravintoloiden numerot")
            .to_string();
        let sub = c
            .tr(
                "Show 7 / 10 instead of dots",
                "Näytä 7 / 10 pisteiden sijaan",
            )
            .to_string();
        y = c.row(
            y,
            &label,
            Some(&sub),
            true,
            Control::Toggle {
                on: s.show_restaurant_index_numbers,
                action: PageAction::IndexNumbers(!s.show_restaurant_index_numbers),
            },
        );
        let label = c.tr("Size", "Koko").to_string();
        let sizes = [
            (c.tr("Small", "Pieni"), "small"),
            (c.tr("Normal", "Normaali"), "normal"),
            (c.tr("Large", "Suuri"), "large"),
        ];
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Segmented(
                sizes
                    .iter()
                    .map(|(l, v)| (l.to_string(), s.widget_scale == *v, PageAction::Scale(v)))
                    .collect(),
            ),
        );
        let label = c.tr("Animations", "Animaatiot").to_string();
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Toggle {
                on: s.animations_enabled,
                action: PageAction::ToggleAnimations,
            },
        );
    }

    // Menu.
    if tab == 3 {
        let label = c.tr("Lunch item layout", "Ruokien asettelu").to_string();
        let layouts = [
            (c.tr("Classic", "Klassinen"), LunchItemDisplayMode::Classic),
            (
                c.tr("Standard", "Tavallinen"),
                LunchItemDisplayMode::Standard,
            ),
            (c.tr("Compact", "Tiivis"), LunchItemDisplayMode::Compact),
        ];
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Segmented(
                layouts
                    .iter()
                    .map(|(l, m)| {
                        (
                            l.to_string(),
                            s.lunch_item_display_mode == *m,
                            PageAction::Layout(*m),
                        )
                    })
                    .collect(),
            ),
        );
        let label = c.tr("Opening hours", "Aukioloajat").to_string();
        let sub = c
            .tr(
                "Status: click the hours to see them as published",
                "Tila: napsauta aikoja nähdäksesi ne sellaisinaan",
            )
            .to_string();
        let times = c.tr("Times", "Kellonajat").to_string();
        let status = c.tr("Status", "Tila").to_string();
        y = c.row(
            y,
            &label,
            Some(&sub),
            true,
            Control::Segmented(vec![
                (times, !s.hours_as_status, PageAction::HoursAsStatus(false)),
                (status, s.hours_as_status, PageAction::HoursAsStatus(true)),
            ]),
        );
        let label = c
            .tr("Show diet labels", "Näytä ruokavaliomerkinnät")
            .to_string();
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Toggle {
                on: s.show_allergens,
                action: PageAction::SetAllergens(!s.show_allergens),
            },
        );
        let label = c.tr("Show prices", "Näytä hinnat").to_string();
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Toggle {
                on: s.show_prices,
                action: PageAction::ToggleShowPrices,
            },
        );
        for (en, fi_s, on, action) in [
            (
                "Student prices",
                "Opiskelijahinnat",
                s.show_student_price,
                PageAction::ToggleStudentPrice,
            ),
            (
                "Staff prices",
                "Henkilökunnan hinnat",
                s.show_staff_price,
                PageAction::ToggleStaffPrice,
            ),
            (
                "Guest prices",
                "Vierailijahinnat",
                s.show_guest_price,
                PageAction::ToggleGuestPrice,
            ),
        ] {
            let label = c.tr(en, fi_s).to_string();
            y = c.row(
                y,
                &label,
                None,
                s.show_prices,
                Control::Toggle { on, action },
            );
        }
        let label = c.tr("Price group names", "Hintaryhmien nimet").to_string();
        let desc = c
            .tr("Classic layout only", "Vain klassisessa asettelussa")
            .to_string();
        let classic = s.lunch_item_display_mode == LunchItemDisplayMode::Classic;
        y = c.row(
            y,
            &label,
            Some(&desc),
            s.show_prices && classic,
            Control::Toggle {
                on: s.show_price_group_names,
                action: PageAction::TogglePriceGroupNames,
            },
        );
    }

    // Highlights.
    if tab == 4 {
        for (en, fi_s, on, action) in [
            (
                "Gluten-free (G)",
                "Gluteeniton (G)",
                s.highlight_gluten_free,
                PageAction::ToggleHighlightG,
            ),
            (
                "Vegan (Veg)",
                "Vegaaninen (Veg)",
                s.highlight_veg,
                PageAction::ToggleHighlightVeg,
            ),
            (
                "Lactose-free (L)",
                "Laktoositon (L)",
                s.highlight_lactose_free,
                PageAction::ToggleHighlightL,
            ),
        ] {
            let label = c.tr(en, fi_s).to_string();
            y = c.row(
                y,
                &label,
                None,
                s.show_allergens,
                Control::Toggle { on, action },
            );
        }
        let t = c
        .tr(
            "Highlighted diet codes stand out in the menu. They need diet labels on.",
            "Korostetut ruokavaliomerkinnät erottuvat ruokalistalla. Ne vaativat ruokavaliomerkinnät päälle.",
        )
        .to_string();
        y = c.footer(y, &t);

        // Favourite dishes and ingredients to watch for.
        y += c.u(10.0);
        let label = c.tr("Favourite dishes", "Suosikkiruoat").to_string();
        let favorites: Vec<(String, bool, PageAction)> = v
            .favorites
            .snippets
            .iter()
            .map(|s| {
                (
                    format!("{s}  ✕"),
                    true,
                    PageAction::RemoveSnippet(s.clone(), false),
                )
            })
            .collect();
        let mut favorites = favorites;
        favorites.push(input_chip(v, false, c.fi));
        let desc = c
        .tr(
            "Dishes containing these are tinted. Type one in, or drag across part of a dish name in the menu; click one here to remove it.",
            "Nämä sisältävät ruoat korostetaan. Kirjoita uusi tai vedä ruokalistalla ruoan nimen osan yli; poista napsauttamalla tästä.",
        )
        .to_string();
        y = c.row(y, &label, Some(&desc), true, Control::Chips(favorites));
        let label = c
            .tr("Ingredients to watch for", "Korostettavat ainesosat")
            .to_string();
        let desc = c
        .tr(
            "Dishes whose name or ingredients mention one of these are tinted. Ingredients are only known for dishes with ⓘ next to them.",
            "Ruoat, joiden nimessä tai ainesosissa jokin näistä mainitaan, näkyvät korostettuina. Ainesosat tiedetään vain ruoista, joissa on ⓘ-merkki.",
        )
        .to_string();
        let chips = ingredient_chips(v, c.fi);
        y = c.row(y, &label, Some(&desc), true, Control::Chips(chips));
    }

    // About, at the end of General.
    if tab == 0 {
        y += (SECTION_GAP - ROW_GAP) * f;
        let t = c.tr("About", "Tietoja").to_string();
        y = c.section(y, &t);
        let label = c
            .tr("Check for updates", "Tarkista päivitykset")
            .to_string();
        let desc = format!("{} {}", c.tr("Version", "Versio"), v.version);
        y = c.row(
            y,
            &label,
            Some(&desc),
            true,
            Control::Link {
                external: false,
                action: PageAction::CheckForUpdates,
            },
        );
        let label = c.tr("Send feedback", "Lähetä palautetta").to_string();
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Link {
                external: true,
                action: PageAction::SendFeedback,
            },
        );
        let label = c
            .tr("Open the app data folder", "Avaa sovelluksen datakansio")
            .to_string();
        y = c.row(
            y,
            &label,
            None,
            true,
            Control::Link {
                external: true,
                action: PageAction::OpenDataFolder,
            },
        );
        let label = c.tr("Diagnostic logging", "Diagnostiikkaloki").to_string();
        let desc = c
            .tr(
                "Writes app activity to a file in the data folder",
                "Kirjoittaa sovelluksen toiminnan tiedostoon datakansiossa",
            )
            .to_string();
        y = c.row(
            y,
            &label,
            Some(&desc),
            true,
            Control::Toggle {
                on: s.enable_logging,
                action: PageAction::ToggleLogging,
            },
        );
    }
    y
}

/// The Settings window's fixed top: the title and a tab strip. Returns
/// where the scrolling content starts.
fn settings_header(c: &mut Ctx, v: &PageView) -> f32 {
    let f = c.f;
    let x = c.u(PAD);
    let w = c.width - 2.0 * x;
    let title = c.tr("Settings", "Asetukset").to_string();
    let ty = 20.0 * f;
    let th = c.text(
        &title,
        PAGE_TITLE,
        x + 2.0 * f,
        ty,
        w,
        c.t.text_primary,
        1.0,
    );
    let labels = [
        c.tr("General", "Yleiset"),
        c.tr("Restaurants", "Ravintolat"),
        c.tr("Appearance", "Ulkoasu"),
        c.tr("Menu", "Ruokalista"),
        c.tr("Highlights", "Korostukset"),
    ];
    let widths: Vec<f32> = labels.iter().map(|l| c.text_width(l, BODY)).collect();
    // Pads the labels as far as the row allows.
    let free = w - widths.iter().sum::<f32>();
    let pad = (free / (2.0 * labels.len() as f32)).clamp(4.0 * f, 12.0 * f);
    let (top, h) = (ty + th + 10.0 * f, 36.0 * f);
    let selected = v.step.min(SETTINGS_TABS - 1);
    let mut tx = x - pad + 2.0 * f;
    for (i, (label, tw)) in labels.iter().zip(widths).enumerate() {
        let r = rf(tx, top, tx + tw + 2.0 * pad, top + h);
        let hovered = c.hit(r, PageAction::Tab(i));
        if hovered && i != selected {
            c.fill(
                rf(r.left, r.top + 2.0 * f, r.right, r.bottom - 2.0 * f),
                4.0 * f,
                c.t.text_primary,
                0.05,
            );
        }
        let ink = if i == selected {
            c.t.text_primary
        } else {
            c.t.text_secondary
        };
        let cx = (r.left + r.right) / 2.0;
        c.centered(label, BODY, cx, top + h / 2.0 - 1.0 * f, ink, 1.0);
        if i == selected {
            let pill = rf(
                cx - 8.0 * f,
                r.bottom - 4.0 * f,
                cx + 8.0 * f,
                r.bottom - 1.0 * f,
            );
            c.fill(pill, 1.5 * f, c.t.accent_fill, 1.0);
        }
        tx = r.right;
    }
    // The content's layer below the frame, with its edge.
    let bottom = top + h;
    c.fill(
        rf(0.0, bottom, c.width, c.clip_bottom),
        0.0,
        c.t.surface,
        1.0,
    );
    c.fill(
        rf(0.0, bottom, c.width, bottom + 1.0 * f),
        0.0,
        c.t.card_stroke,
        1.0,
    );
    bottom + 1.0 * f
}

fn setup_content(c: &mut Ctx, v: &PageView, top: f32) -> f32 {
    let s = v.settings;
    let f = c.f;
    let mut y = top;
    // The restaurants come second, after the look.
    let step = match v.step {
        0 | 1 => v.step,
        n => n - 1,
    };
    if v.step == 1 {
        let t = c.tr("Restaurants", "Ravintolat").to_string();
        let sub = c
            .tr(
                "Pick the ones to show and their order. Number keys 1–9 and 0 go to the first ten.",
                "Valitse näytettävät ja niiden järjestys. Numeronäppäimet 1–9 ja 0 vievät kymmeneen ensimmäiseen.",
            )
            .to_string();
        y = c.heading(y, &t, Some(&sub));
        return c.restaurant_list(y, v.restaurants);
    }
    match step {
        0 => {
            let (t, sub) = (
                c.tr("Choose a look", "Valitse ulkoasu").to_string(),
                c.tr(
                    "You can change this later in Settings.",
                    "Voit vaihtaa tämän myöhemmin asetuksista.",
                )
                .to_string(),
            );
            y = c.heading(y, &t, Some(&sub));
            let fluent = win11::is_windows11(&s.theme);
            let cap = c
                .tr(
                    "Like Windows 11, light or dark with the system",
                    "Kuten Windows 11, vaalea tai tumma järjestelmän mukaan",
                )
                .to_string();
            y = c.option_card(
                y,
                "Fluent 2",
                Some(&cap),
                fluent,
                false,
                Some(Example::Look { fluent: true }),
                PageAction::Look(true),
            );
            let title = c.tr("Classic", "Klassinen").to_string();
            let cap = c
                .tr(
                    "The original retro look",
                    "Alkuperäinen retroulkoasu",
                )
                .to_string();
            y = c.option_card(
                y,
                &title,
                Some(&cap),
                !fluent,
                false,
                Some(Example::Look { fluent: false }),
                PageAction::Look(false),
            );
        }
        1 => {
            let t = c.tr("Customer group", "Asiakasryhmä").to_string();
            let sub = c
                .tr("Which prices to show.", "Mitkä hinnat näytetään.")
                .to_string();
            y = c.heading(y, &t, Some(&sub));
            let current = PriceChoice::of(s);
            for (choice, en, fi_s) in [
                (PriceChoice::All, "All prices", "Kaikki hinnat"),
                (PriceChoice::Student, "Student", "Opiskelija"),
                (PriceChoice::Staff, "Staff", "Henkilökunta"),
                (PriceChoice::Guest, "Guest", "Vierailija"),
                (PriceChoice::None, "No prices", "Ei hintoja"),
            ] {
                let title = c.tr(en, fi_s).to_string();
                y = c.option_card(
                    y,
                    &title,
                    None,
                    current == Some(choice),
                    false,
                    None,
                    PageAction::Prices(choice),
                );
            }
        }
        2 => {
            let t = c
                .tr("Show diet labels?", "Näytetäänkö ruokavaliomerkinnät?")
                .to_string();
            y = c.heading(y, &t, None);
            let default = c.tr("Default", "Oletus").to_string();
            let show = c.tr("Show", "Näytä").to_string();
            let hide = c.tr("Hide", "Piilota").to_string();
            y = c.option_card(
                y,
                &show,
                Some(&default),
                s.show_allergens,
                false,
                Some(Example::Dish { labels: true }),
                PageAction::SetAllergens(true),
            );
            y = c.option_card(
                y,
                &hide,
                None,
                !s.show_allergens,
                false,
                Some(Example::Dish { labels: false }),
                PageAction::SetAllergens(false),
            );
        }
        3 => {
            let t = c.tr("Menu", "Ruokalista").to_string();
            y = c.heading(y, &t, None);
            let default = c.tr("Default", "Oletus").to_string();
            let standard_note = c
                .tr(
                    "Price first, group name under the dishes",
                    "Hinta ensin, ryhmän nimi ruokien alla",
                )
                .to_string();
            let compact_note = c
                .tr("Hides lunch names", "Piilottaa lounaiden nimet")
                .to_string();
            let mode = s.lunch_item_display_mode;
            for (m, en, fi_s, cap) in [
                (
                    LunchItemDisplayMode::Classic,
                    "Classic",
                    "Klassinen",
                    &default,
                ),
                (
                    LunchItemDisplayMode::Standard,
                    "Standard",
                    "Tavallinen",
                    &standard_note,
                ),
                (
                    LunchItemDisplayMode::Compact,
                    "Compact",
                    "Tiivis",
                    &compact_note,
                ),
            ] {
                let title = c.tr(en, fi_s).to_string();
                y = c.option_card(
                    y,
                    &title,
                    Some(cap),
                    mode == m,
                    false,
                    Some(Example::Menu(m)),
                    PageAction::Layout(m),
                );
            }
        }
        4 => {
            let t = c.tr("Opening hours", "Aukioloajat").to_string();
            let sub = c
                .tr(
                    "With Status, click the hours to see them as published.",
                    "Tila-muodossa voit napsauttaa aikoja nähdäksesi ne sellaisinaan.",
                )
                .to_string();
            y = c.heading(y, &t, Some(&sub));
            for (status, en, fi_s) in [(false, "Times", "Kellonajat"), (true, "Status", "Tila")] {
                let title = c.tr(en, fi_s).to_string();
                y = c.option_card(
                    y,
                    &title,
                    None,
                    s.hours_as_status == status,
                    false,
                    Some(Example::Hours { status }),
                    PageAction::HoursAsStatus(status),
                );
            }
        }
        5 => {
            let t = c
                .tr("Diets to highlight", "Korostettavat ruokavaliot")
                .to_string();
            let sub = c
                .tr(
                    "Dishes marked with these stand out in the menu. Pick any, or none.",
                    "Näillä merkityt ruoat erottuvat ruokalistalla. Valitse mitkä tahansa tai ei yhtään.",
                )
                .to_string();
            y = c.heading(y, &t, Some(&sub));
            for (en, fi_s, code, on, action) in [
                (
                    "Gluten-free",
                    "Gluteeniton",
                    "G",
                    s.highlight_gluten_free,
                    PageAction::ToggleHighlightG,
                ),
                (
                    "Vegan",
                    "Vegaaninen",
                    "Veg",
                    s.highlight_veg,
                    PageAction::ToggleHighlightVeg,
                ),
                (
                    "Lactose-free",
                    "Laktoositon",
                    "L",
                    s.highlight_lactose_free,
                    PageAction::ToggleHighlightL,
                ),
            ] {
                let title = c.tr(en, fi_s).to_string();
                y = c.option_card(y, &title, Some(code), on, true, None, action);
            }
            if !s.show_allergens {
                let x = c.u(PAD);
                let w = c.width - 2.0 * x;
                let note = c
                    .tr("Diet labels are hidden, so nothing is highlighted until you show them.", "Ruokavaliomerkinnät on piilotettu, joten mitään ei korosteta ennen kuin ne näytetään.")
                    .to_string();
                y += c.text(&note, DETAIL, x, y, w, c.t.caution, 1.0) + 8.0 * f;
            }
        }
        6 => {
            let t = c
                .tr("Ingredients to watch for", "Korostettavat ainesosat")
                .to_string();
            let sub = c
                .tr(
                    "Dishes whose name or ingredients mention one of these are tinted. Ingredients are only known for dishes with ⓘ next to them.",
                    "Ruoat, joiden nimessä tai ainesosissa jokin näistä mainitaan, näkyvät korostettuina. Ainesosat tiedetään vain ruoista, joissa on ⓘ-merkki.",
                )
                .to_string();
            y = c.heading(y, &t, Some(&sub));
            let x = c.u(PAD);
            let w = c.width - 2.0 * x;
            let chips = ingredient_chips(v, c.fi);
            let labels: Vec<&str> = chips.iter().map(|(l, _, _)| l.as_str()).collect();
            let (rects, h) = c.chip_layout(&labels, w);
            for ((label, selected, action), r) in chips.iter().zip(rects) {
                let r = rf(r.left + x, r.top + y, r.right + x, r.bottom + y);
                c.chip(r, label, *selected, action.clone(), true);
            }
            y += h + 12.0 * f;
            let note = c
                .tr(
                    "You can also drag across part of a dish name in the menu to tint dishes like it.",
                    "Voit myös vetää ruokalistalla ruoan nimen osan yli korostaaksesi samanlaiset ruoat.",
                )
                .to_string();
            y += c.text(&note, DETAIL, x, y, w, c.t.text_secondary, 1.0) + 8.0 * f;
        }
        _ => {
            let t = c.tr("Keyboard shortcuts", "Pikanäppäimet").to_string();
            let sub = c
                .tr("With the menu open:", "Kun ruokalista on auki:")
                .to_string();
            y = c.heading(y, &t, Some(&sub));
            let last = if v.restaurant_count >= 10 {
                "0".to_string()
            } else {
                v.restaurant_count.max(1).to_string()
            };
            let mut rows: Vec<(Vec<String>, String)> = vec![
                (
                    vec!["←".into(), "→".into()],
                    c.tr("Switch restaurant", "Vaihda ravintolaa").into(),
                ),
                (
                    vec!["1".into(), "–".into(), last],
                    c.tr("Jump to a restaurant", "Siirry ravintolaan").into(),
                ),
            ];
            if win11::is_windows11(&s.theme) {
                rows.push((
                    vec!["↑".into(), "↓".into()],
                    c.tr("Scroll the menu", "Selaa ruokalistaa").into(),
                ));
            }
            rows.push((vec!["Esc".into()], c.tr("Close", "Sulje").into()));
            let x = c.u(PAD);
            for (keys, action) in rows {
                let cy = y + 14.0 * f;
                let mut kx = x;
                for key in &keys {
                    if key == "–" {
                        let tw = c.text_width(key, SMALL);
                        c.centered(
                            key,
                            SMALL,
                            kx + tw / 2.0 + 2.0 * f,
                            cy,
                            c.t.text_secondary,
                            1.0,
                        );
                        kx += tw + 8.0 * f;
                    } else {
                        kx += c.keycap(kx, cy, key) + 4.0 * f;
                    }
                }
                if let Some(laid) = c.laid(&action, BODY, c.width - x - 110.0 * f) {
                    let h = laid.height();
                    c.draw(&laid, x + 110.0 * f, cy - h / 2.0, c.t.text_primary, 1.0);
                }
                y += 40.0 * f;
            }
        }
    }
    y
}

/// The setup's fixed top bar: back, the step dots and the language.
fn setup_top_bar(c: &mut Ctx, v: &PageView) {
    let f = c.f;
    let h = SETUP_TOP_BAR * f;
    c.fill(rf(0.0, 0.0, c.width, h), 0.0, c.t.surface, 1.0);
    let cy = h / 2.0;
    if v.step > 0 {
        let r = rf(12.0 * f, cy - 16.0 * f, 44.0 * f, cy + 16.0 * f);
        if c.hit(r, PageAction::Back) {
            c.fill(r, 4.0 * f, c.t.subtle_hover, 1.0);
        }
        c.glyph(
            GLYPH_CHEVRON_LEFT,
            13.0,
            28.0 * f,
            cy,
            c.t.text_primary,
            1.0,
        );
    }
    // Dots, the current one a short capsule.
    let gap = 5.0 * f;
    let dot = 5.0 * f;
    let wide = 16.0 * f;
    let total = wide + (SETUP_STEPS as f32 - 1.0) * (dot + gap);
    let mut x = c.width / 2.0 - total / 2.0;
    for i in 0..SETUP_STEPS {
        let w = if i == v.step { wide } else { dot };
        let alpha = if i == v.step { 1.0 } else { 0.25 };
        c.fill(
            rf(x, cy - dot / 2.0, x + w, cy + dot / 2.0),
            dot / 2.0,
            c.t.text_primary,
            alpha,
        );
        x += w + gap;
    }
    let options = vec![
        (
            "FI".to_string(),
            v.settings.language == "fi",
            PageAction::Language("fi"),
        ),
        (
            "EN".to_string(),
            v.settings.language != "fi",
            PageAction::Language("en"),
        ),
    ];
    let widths: Vec<f32> = vec![40.0 * f, 40.0 * f];
    let right = c.width - 16.0 * f;
    // Drawn on the surface, so the segmented well uses the card colour.
    c.segmented(right - 80.0 * f, cy - 16.0 * f, &options, &widths, true);
}

fn setup_bottom_bar(c: &mut Ctx, v: &PageView, height: f32, divider: bool) {
    let f = c.f;
    let top = height - SETUP_BOTTOM_BAR * f;
    c.fill(rf(0.0, top, c.width, height), 0.0, c.t.surface, 1.0);
    if divider {
        c.fill(rf(0.0, top, c.width, top + 1.0), 0.0, c.t.divider, 1.0);
    }
    let last = v.step + 1 >= SETUP_STEPS;
    let label = if last {
        c.tr("Done", "Valmis")
    } else {
        c.tr("Continue", "Jatka")
    }
    .to_string();
    let w = (c.text_width(&label, BODY) + 40.0 * f).max(110.0 * f);
    let bh = 32.0 * f;
    let right = c.width - PAD * f;
    let by = top + (SETUP_BOTTOM_BAR * f - bh) / 2.0;
    let r = rf(right - w, by, right, by + bh);
    let action = if last {
        PageAction::Finish
    } else {
        PageAction::Next
    };
    let hovered = c.hit(r, action);
    let fill = if hovered {
        lerp_color(c.t.accent_fill, c.t.surface, 0.1)
    } else {
        c.t.accent_fill
    };
    c.fill(r, 4.0 * f, fill, 1.0);
    let ink = on_accent(&c.t);
    c.centered(&label, BODY, right - w / 2.0, by + bh / 2.0, ink, 1.0);
}

fn draw_scroll_indicator(c: &Ctx, top: f32, bottom: f32, total: f32, offset: f32) {
    let f = c.f;
    let viewport = bottom - top;
    if total <= viewport + 0.5 {
        return;
    }
    let track = viewport - 8.0 * f;
    let thumb = (track * viewport / total).max(24.0 * f);
    let max = total - viewport;
    let y = top + 4.0 * f + (track - thumb) * (offset / max).clamp(0.0, 1.0);
    c.fill(
        rf(c.width - 7.0 * f, y, c.width - 4.0 * f, y + thumb),
        1.5 * f,
        c.t.text_tertiary,
        0.6,
    );
}

/// Paints the page into `hdc`, whose client area is `rect`. Returns where
/// its controls are, or `None` if Direct2D failed.
pub fn paint_page(hdc: HDC, rect: &RECT, dpi: u32, v: &PageView) -> Option<PagePaint> {
    let (frame, t) = page_colors(v.settings, v.kind);
    let f = dpi.max(96) as f32 / 96.0;
    let width = (rect.right - rect.left) as f32;
    let height = (rect.bottom - rect.top) as f32;
    let classic_theme = classic_preview_theme(v.settings);
    let result = with_engine(|e| unsafe {
        if e.target.BindDC(hdc, rect).is_err() {
            return None;
        }
        e.target.BeginDraw();
        e.target.Clear(Some(&d2d_color(frame, 1.0)));
        let mut c = Ctx {
            e,
            t,
            f,
            width,
            fi: v.settings.language == "fi",
            mouse: v.mouse.map(|(x, y)| (x as f32, y as f32)),
            hits: Vec::new(),
            clip_top: 0.0,
            clip_bottom: height,
            classic: classic_theme.clone(),
        };
        let scroll_max = match v.kind {
            PageKind::Settings => {
                let top = settings_header(&mut c, v);
                c.clip_top = top;
                c.e.target
                    .PushAxisAlignedClip(&rf(0.0, top, width, height), D2D1_ANTIALIAS_MODE_ALIASED);
                let end = settings_content(&mut c, v, top + 16.0 * f - v.scroll);
                c.e.target.PopAxisAlignedClip();
                let total = end + v.scroll - top + PAD * f;
                draw_scroll_indicator(&c, top, height, total, v.scroll);
                c.clip_top = 0.0;
                (total - (height - top)).max(0.0)
            }
            PageKind::Setup => {
                let top = SETUP_TOP_BAR * f;
                let bottom = height - SETUP_BOTTOM_BAR * f;
                c.clip_top = top;
                c.clip_bottom = bottom;
                c.e.target
                    .PushAxisAlignedClip(&rf(0.0, top, width, bottom), D2D1_ANTIALIAS_MODE_ALIASED);
                let end = setup_content(&mut c, v, top + 8.0 * f - v.scroll);
                c.e.target.PopAxisAlignedClip();
                let total = end + v.scroll - top + 8.0 * f;
                let max = (total - (bottom - top)).max(0.0);
                draw_scroll_indicator(&c, top, bottom, total, v.scroll);
                c.clip_top = 0.0;
                c.clip_bottom = height;
                setup_top_bar(&mut c, v);
                setup_bottom_bar(&mut c, v, height, max > 0.5 && v.scroll < max - 0.5);
                max
            }
        };
        let hits = std::mem::take(&mut c.hits);
        drop(c);
        if e.target.EndDraw(None, None).is_err() {
            return None;
        }
        Some(PagePaint { hits, scroll_max })
    });
    match result {
        Some(Some(paint)) => Some(paint),
        Some(None) => {
            // A lost target is recreated on the next paint.
            super::fluent::release();
            None
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_choices_round_trip() {
        for choice in [
            PriceChoice::All,
            PriceChoice::Student,
            PriceChoice::Staff,
            PriceChoice::Guest,
            PriceChoice::None,
        ] {
            let mut s = Settings::default();
            choice.apply(&mut s);
            assert_eq!(PriceChoice::of(&s), Some(choice));
        }
        // The default, student and staff, is a mix none of the cards names.
        assert_eq!(PriceChoice::of(&Settings::default()), None);
    }

    #[test]
    fn no_prices_keeps_the_groups_for_later() {
        let mut s = Settings::default();
        PriceChoice::None.apply(&mut s);
        assert!(!s.show_prices);
        assert!(s.show_student_price && s.show_staff_price);
    }
}
