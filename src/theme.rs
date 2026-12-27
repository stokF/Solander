//! The app's whole look, in one place.
//!
//! The palette comes from a clothbound book: deep navy cloth for the window,
//! paper-white text, and gilt (gold foil) as the one accent. Gilt is kept for
//! what deserves attention: the main action, your ratings, what's in progress
//! and whatever is selected. Covers bring the rest of the colour, and the
//! selected item's cover lights the detail panel.
//!
//! Titles are set in Literata, a typeface made for books; everything else in
//! Hanken Grotesk; icons come from Phosphor. All three are bundled from
//! `assets/fonts`, next to their licences (the SIL Open Font License for the
//! typefaces, MIT for the icons).

use std::sync::Arc;

use eframe::egui::{
    Button, Color32, Context, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily,
    FontId, FontTweak, Frame, Margin, Mesh, Painter, Rect, Response, RichText, Sense, Shadow,
    Shape, Stroke, StrokeKind, Style, TextStyle, Theme, ThemePreference, Ui, Visuals, pos2,
    style::{ScrollStyle, Selection, WidgetVisuals},
    text::{LayoutJob, TextFormat},
    vec2,
};

use crate::model::{MediaKind, Status};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

// ----- Palette -----

/// The window: deep navy, like book cloth.
pub const NIGHT: Color32 = hex(0x121826);
/// Panels and cards, a step up from the window.
pub const BOARD: Color32 = hex(0x19202F);
/// Text boxes and the tracks controls sit in, a step down.
pub const WELL: Color32 = hex(0x0E1320);
/// Buttons.
pub const RAISED: Color32 = hex(0x232B3D);
pub const RAISED_HOVER: Color32 = hex(0x2D374C);
/// Hairlines between things.
pub const RULE: Color32 = hex(0x2A3347);
pub const RULE_FAINT: Color32 = hex(0x1D2536);
pub const RULE_HOVER: Color32 = hex(0x3A4660);
/// Text, from most to least important.
pub const PAPER: Color32 = hex(0xECE6DA);
pub const TEXT: Color32 = hex(0xD6D0C4);
pub const INK_WASH: Color32 = hex(0x9AA3B4);
pub const FADED: Color32 = hex(0x7A849A);
/// The accent: gold foil.
pub const GILT: Color32 = hex(0xD2B06A);
pub const GILT_BRIGHT: Color32 = hex(0xE4C686);
/// Text on gilt.
pub const ON_GILT: Color32 = hex(0x1E180A);
/// Errors.
pub const ROSE: Color32 = hex(0xE0918B);
/// Deleting.
const DANGER: Color32 = hex(0xA4453F);
const DANGER_HOVER: Color32 = hex(0xB9524B);

pub fn status_color(status: Status) -> Color32 {
    match status {
        Status::Planned => hex(0x8FA8CF),
        Status::InProgress => GILT,
        Status::Finished => hex(0x8DBA98),
        Status::OnHold => hex(0xB9A0D4),
        Status::Dropped => hex(0xD48A8A),
    }
}

/// Book-cloth colours for the covers the app binds itself when there's no art.
const CLOTHS: [Color32; 8] = [
    hex(0x5B2A33), // oxblood
    hex(0x2C4A3B), // bottle green
    hex(0x2A4268), // navy
    hex(0x4B3052), // plum
    hex(0x75552A), // ochre
    hex(0x1F4B55), // teal
    hex(0x474D5E), // slate
    hex(0x6B3A28), // rust
];

/// The cloth an item without cover art is bound in. Always the same for the same title.
pub fn cloth_color(title: &str) -> Color32 {
    let hash = title
        .trim()
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3)
        });
    CLOTHS[(hash % CLOTHS.len() as u64) as usize]
}

/// The gilt used for lettering on cloth: a little brighter than the accent,
/// so small type stays legible.
pub const FOIL: Color32 = hex(0xDEC27F);

/// A colour as light to cast: same hue, brightened so dark cloth and dark art
/// still glow visibly.
pub fn as_light(color: Color32) -> Color32 {
    let [r, g, b, _] = color.to_array();
    let brightest = r.max(g).max(b).max(1) as f32;
    let scale = 205.0 / brightest;
    let channel = |value: u8| (value as f32 * scale).round().min(255.0) as u8;
    Color32::from_rgb(channel(r), channel(g), channel(b))
}

pub fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
    Color32::from_rgb(
        lerp(from.r(), to.r()),
        lerp(from.g(), to.g()),
        lerp(from.b(), to.b()),
    )
}

/// `color` at a fraction of full opacity.
pub fn faded(color: Color32, opacity: f32) -> Color32 {
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

// ----- Icons -----

/// Phosphor icons (regular weight) used around the app.
pub mod icon {
    pub const BOOK: &str = "\u{e0e6}";
    pub const FILM: &str = "\u{e8c2}";
    pub const SHOW: &str = "\u{eae6}";
    pub const GAME: &str = "\u{e26e}";
    pub const LIBRARY: &str = "\u{e758}";
    pub const SEARCH: &str = "\u{e30c}";
    pub const PLUS: &str = "\u{e3d4}";
    pub const MORE: &str = "\u{e1fe}";
    pub const CLOSE: &str = "\u{e4f6}";
    pub const TRASH: &str = "\u{e4a6}";
    // Phosphor names these the other way round; these follow the arrows drawn.
    pub const SORT_UP: &str = "\u{e446}";
    pub const SORT_DOWN: &str = "\u{e444}";
    pub const ARROW_UP: &str = "\u{e08e}";
    pub const ARROW_DOWN: &str = "\u{e03e}";
    pub const TABLE: &str = "\u{e5a2}";
    pub const CARDS: &str = "\u{e464}";
    pub const POSTERS: &str = "\u{e296}";
    pub const STAR: &str = "\u{e46a}";
    pub const CHECK: &str = "\u{e182}";
    pub const REFRESH: &str = "\u{e036}";
    pub const IMAGES: &str = "\u{e836}";
    pub const LINK: &str = "\u{e2e6}";
    pub const EXPORT: &str = "\u{eaf0}";
    pub const FOLDER: &str = "\u{e25a}";
    pub const WARNING: &str = "\u{e4e2}";
    pub const INFO: &str = "\u{e2ce}";
    pub const UPLOAD: &str = "\u{e4c0}";
    pub const PENCIL: &str = "\u{e3b4}";
    pub const MINUS: &str = "\u{e32a}";
    pub const CALENDAR: &str = "\u{e10a}";
    pub const BACKLOG: &str = "\u{e6ac}";
    pub const HANDLE: &str = "\u{eae2}";
    pub const PLAY: &str = "\u{e3d0}";
    pub const TO_TOP: &str = "\u{e066}";
    pub const TO_BOTTOM: &str = "\u{e05c}";
    // Importing.
    pub const KEY: &str = "\u{e2d6}";
    pub const OPEN_EXTERNAL: &str = "\u{e5de}";
    pub const DOWNLOAD: &str = "\u{e20c}";
    pub const FILE_CSV: &str = "\u{eb1c}";
    pub const FILE_ZIP: &str = "\u{e958}";
    pub const SYNC: &str = "\u{e094}";
    // Stats.
    pub const CHART: &str = "\u{e150}";
    pub const ARCHIVE: &str = "\u{e00c}";
    // Updates.
    pub const ARROW_CIRCLE_UP: &str = "\u{e030}";
    // Staying offline.
    pub const OFFLINE: &str = "\u{e4f2}";
}

/// Each kind's colour, where kinds are told apart by colour (the stats shelf).
pub fn kind_color(kind: MediaKind) -> Color32 {
    match kind {
        MediaKind::Book => GILT,
        MediaKind::Film => hex(0x8FA8CF),
        MediaKind::Show => hex(0x8DBA98),
        MediaKind::Game => hex(0xB9A0D4),
    }
}

pub fn kind_icon(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Book => icon::BOOK,
        MediaKind::Film => icon::FILM,
        MediaKind::Show => icon::SHOW,
        MediaKind::Game => icon::GAME,
    }
}

// ----- Type -----

const MEDIUM: &str = "medium";
const SEMIBOLD: &str = "semibold";
const SERIF: &str = "serif";

macro_rules! font_file {
    ($name:literal) => {
        include_bytes!(concat!("../assets/fonts/", $name))
    };
}

const FONT_FILES: [(&str, &[u8]); 8] = [
    ("hanken-400", font_file!("HankenGrotesk-400-latin.ttf")),
    (
        "hanken-400-ext",
        font_file!("HankenGrotesk-400-latin-ext.ttf"),
    ),
    ("hanken-500", font_file!("HankenGrotesk-500-latin.ttf")),
    (
        "hanken-500-ext",
        font_file!("HankenGrotesk-500-latin-ext.ttf"),
    ),
    ("hanken-600", font_file!("HankenGrotesk-600-latin.ttf")),
    (
        "hanken-600-ext",
        font_file!("HankenGrotesk-600-latin-ext.ttf"),
    ),
    ("literata-600", font_file!("Literata-600-latin.ttf")),
    ("literata-600-ext", font_file!("Literata-600-latin-ext.ttf")),
];
const PHOSPHOR: &[u8] = font_file!("Phosphor.ttf");

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Literata, for titles.
pub fn serif(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SERIF.into()))
}

fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    // egui's own fonts stay at the end of each family, for scripts and symbols ours lack.
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (name, bytes) in FONT_FILES {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    fonts.font_data.insert(
        "phosphor".to_owned(),
        Arc::new(FontData::from_static(PHOSPHOR).tweak(FontTweak {
            scale: 1.08,
            y_offset_factor: 0.07,
            ..FontTweak::default()
        })),
    );
    let family = |own: &[&str]| -> Vec<String> {
        own.iter()
            .copied()
            .chain(["phosphor"])
            .map(str::to_owned)
            .chain(fallbacks.iter().cloned())
            .collect()
    };
    fonts.families.insert(
        FontFamily::Proportional,
        family(&["hanken-400", "hanken-400-ext"]),
    );
    fonts.families.insert(
        FontFamily::Name(MEDIUM.into()),
        family(&["hanken-500", "hanken-500-ext"]),
    );
    fonts.families.insert(
        FontFamily::Name(SEMIBOLD.into()),
        family(&["hanken-600", "hanken-600-ext"]),
    );
    fonts.families.insert(
        FontFamily::Name(SERIF.into()),
        family(&["literata-600", "literata-600-ext", "hanken-600"]),
    );
    ctx.set_fonts(fonts);
}

// ----- Style -----

/// Installs the fonts and the dark theme. Call once at startup.
pub fn apply(ctx: &Context) {
    install_fonts(ctx);
    // Dark only: this palette is the app's look. Dark also darkens the
    // Windows title bar to match.
    ctx.set_theme(ThemePreference::Dark);
    ctx.style_mut_of(Theme::Dark, style);
}

fn style(style: &mut Style) {
    // Labels aren't selectable, so clicks on rows and cards go to the row or card.
    style.interaction.selectable_labels = false;
    style.text_styles = [
        (TextStyle::Heading, serif(22.0)),
        (TextStyle::Body, body(14.0)),
        (TextStyle::Button, medium(13.5)),
        (TextStyle::Small, body(12.5)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into();

    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(8.0, 6.0);
    spacing.button_padding = vec2(12.0, 5.0);
    spacing.interact_size = vec2(36.0, 30.0);
    spacing.menu_margin = Margin::same(6);
    spacing.window_margin = Margin::same(22);
    spacing.icon_width = 16.0;
    spacing.icon_width_inner = 9.0;
    spacing.icon_spacing = 8.0;
    spacing.tooltip_width = 320.0;
    spacing.combo_height = 320.0;
    spacing.scroll = ScrollStyle::floating();

    let visuals = &mut style.visuals;
    *visuals = Visuals::dark();
    visuals.weak_text_color = Some(INK_WASH);
    visuals.hyperlink_color = GILT;
    visuals.faint_bg_color = BOARD;
    visuals.extreme_bg_color = WELL;
    visuals.text_edit_bg_color = Some(WELL);
    visuals.warn_fg_color = GILT;
    visuals.error_fg_color = ROSE;
    visuals.panel_fill = NIGHT;
    visuals.window_fill = hex(0x1C2434);
    visuals.window_stroke = Stroke::new(1.0, RULE);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.window_highlight_topmost = false;
    visuals.window_shadow = Shadow {
        offset: [0, 18],
        blur: 48,
        spread: 0,
        color: Color32::from_black_alpha(150),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 10],
        blur: 30,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.selection = Selection {
        bg_fill: mix(BOARD, GILT, 0.28),
        stroke: Stroke::new(1.0, GILT),
    };
    visuals.text_cursor.stroke = Stroke::new(2.0, GILT);
    visuals.interact_cursor = Some(CursorIcon::PointingHand);
    visuals.table.striped = false;
    visuals.table.hovered_row_fill = Some(hex(0x182133));
    visuals.table.selected_row_fill = Some(mix(NIGHT, GILT, 0.09));
    visuals.table.row_stroke = Stroke::new(1.0, RULE_FAINT);
    visuals.table.header_stroke = Stroke::new(1.0, RULE);
    visuals.table.cell_margin = Margin::symmetric(8, 6);

    let radius = CornerRadius::same(8);
    let state = |fill: Color32, stroke: Stroke, text: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: stroke,
        corner_radius: radius,
        fg_stroke: Stroke::new(1.5, text),
        expansion: 0.0,
    };
    let widgets = &mut visuals.widgets;
    widgets.noninteractive = WidgetVisuals {
        fg_stroke: Stroke::new(1.0, TEXT),
        ..state(BOARD, Stroke::new(1.0, RULE), TEXT)
    };
    widgets.inactive = state(RAISED, Stroke::NONE, TEXT);
    widgets.hovered = state(RAISED_HOVER, Stroke::new(1.0, RULE_HOVER), PAPER);
    widgets.active = state(mix(RAISED_HOVER, GILT, 0.12), Stroke::new(1.0, GILT), PAPER);
    widgets.open = state(RAISED_HOVER, Stroke::new(1.0, RULE), PAPER);
}

// ----- Controls -----

/// The main action on a screen: gilt, with dark lettering.
pub fn primary_button(ui: &mut Ui, label: &str) -> Response {
    filled_button(ui, label, [GILT, GILT_BRIGHT], ON_GILT)
}

/// For deleting.
pub fn danger_button(ui: &mut Ui, label: &str) -> Response {
    filled_button(ui, label, [DANGER, DANGER_HOVER], PAPER)
}

fn filled_button(ui: &mut Ui, label: &str, [fill, hover]: [Color32; 2], text: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), semibold(13.5), text);
    let height = ui.spacing().interact_size.y.max(galley.size().y + 10.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 30.0, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            mix(fill, Color32::BLACK, 0.1)
        } else if response.hovered() {
            hover
        } else {
            fill
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, text);
        focus_ring(ui, &response, rect);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A quiet button: only its label until you point at it.
pub fn ghost_button(text: RichText) -> Button<'static> {
    Button::new(text).frame_when_inactive(false)
}

/// A square button with just an icon. The tooltip says what it does.
pub fn icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    let text = RichText::new(icon).font(body(17.0));
    ui.add(ghost_button(text).min_size(vec2(30.0, 30.0)))
        .on_hover_text(tooltip)
}

/// A gilt ring around whatever has keyboard focus.
pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(10),
            Stroke::new(1.5, GILT_BRIGHT),
            StrokeKind::Outside,
        );
    }
}

/// One choice in a [`segmented`] control.
pub struct Segment<'a, T> {
    pub value: T,
    pub icon: Option<&'a str>,
    pub label: &'a str,
    pub count: Option<usize>,
    pub tooltip: Option<&'a str>,
}

impl<'a, T> Segment<'a, T> {
    pub fn new(value: T, label: &'a str) -> Self {
        Self {
            value,
            icon: None,
            label,
            count: None,
            tooltip: None,
        }
    }

    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    pub fn tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }
}

/// Choices side by side in a sunken track; the chosen one sits raised.
/// Returns true when the choice changes.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    current: &mut T,
    segments: &[Segment<'_, T>],
) -> bool {
    let mut changed = false;
    Frame::new()
        .fill(WELL)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
            ui.horizontal(|ui| {
                for segment in segments {
                    let selected = *current == segment.value;
                    if segment_button(ui, segment, selected).clicked() && !selected {
                        *current = segment.value;
                        changed = true;
                    }
                }
            });
        });
    changed
}

fn segment_button<T>(ui: &mut Ui, segment: &Segment<'_, T>, selected: bool) -> Response {
    let text = if selected { PAPER } else { INK_WASH };
    let mut job = LayoutJob::default();
    if let Some(icon) = segment.icon {
        job.append(icon, 0.0, TextFormat::simple(body(15.0), text));
    }
    if !segment.label.is_empty() {
        let gap = if segment.icon.is_some() { 6.0 } else { 0.0 };
        job.append(segment.label, gap, TextFormat::simple(medium(13.5), text));
    }
    if let Some(count) = segment.count {
        let color = if selected { INK_WASH } else { FADED };
        job.append(
            &count.to_string(),
            7.0,
            TextFormat::simple(body(12.5), color),
        );
    }
    let galley = ui.painter().layout_job(job);
    let padding = vec2(if segment.label.is_empty() { 7.0 } else { 11.0 }, 4.0);
    let size = vec2(
        galley.size().x + padding.x * 2.0,
        26.0f32.max(galley.size().y + padding.y * 2.0),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.add(
                Shadow {
                    offset: [0, 1],
                    blur: 4,
                    spread: 0,
                    color: Color32::from_black_alpha(70),
                }
                .as_shape(rect, CornerRadius::same(7)),
            );
            painter.rect_filled(rect, CornerRadius::same(7), RAISED_HOVER);
        } else if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same(7), RAISED);
        }
        let top_left = pos2(
            rect.left() + padding.x,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(top_left, galley, text);
        focus_ring(ui, &response, rect);
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    match segment.tooltip {
        Some(tooltip) => response.on_hover_text(tooltip),
        None => response,
    }
}

// ----- Light and shadow -----

/// The shadow under a cover, as if it stood a little off the page.
pub fn cover_shadow(painter: &Painter, rect: Rect, radius: u8) {
    painter.add(
        Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(140),
        }
        .as_shape(rect, CornerRadius::same(radius)),
    );
}

/// The light a cover casts around itself when you point at it.
pub fn cover_halo(painter: &Painter, rect: Rect, radius: u8, light: Color32) {
    painter.add(
        Shadow {
            offset: [0, 8],
            blur: 44,
            spread: 2,
            color: faded(light, 0.5),
        }
        .as_shape(rect, CornerRadius::same(radius)),
    );
}

/// A wash of a cover's colour that fades down from the top of `rect`,
/// strongest at the top left, where the cover sits.
pub fn paint_glow(painter: &Painter, rect: Rect, light: Color32, strength: f32) {
    const ROWS: u32 = 16;
    const COLUMNS: u32 = 6;
    let mut mesh = Mesh::default();
    for row in 0..=ROWS {
        let down = row as f32 / ROWS as f32;
        let fall = (1.0 - down).powi(2);
        for column in 0..=COLUMNS {
            let across = column as f32 / COLUMNS as f32;
            let alpha = strength * fall * (1.0 - 0.5 * across);
            mesh.colored_vertex(
                pos2(
                    rect.left() + rect.width() * across,
                    rect.top() + rect.height() * down,
                ),
                faded(light, alpha),
            );
        }
    }
    let stride = COLUMNS + 1;
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let top_left = row * stride + column;
            let bottom_left = top_left + stride;
            mesh.add_triangle(top_left, top_left + 1, bottom_left);
            mesh.add_triangle(top_left + 1, bottom_left + 1, bottom_left);
        }
    }
    painter.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloth_is_stable_per_title() {
        assert_eq!(cloth_color("Dune"), cloth_color("  dune "));
        let distinct: std::collections::HashSet<_> =
            ["Dune", "Arrival", "Severance", "Andor", "Bluey", "Hades II"]
                .into_iter()
                .map(cloth_color)
                .collect();
        assert!(distinct.len() >= 3, "titles spread across cloths");
    }

    #[test]
    fn light_keeps_the_hue_but_is_bright_enough_to_see() {
        let light = as_light(hex(0x5B2A33));
        assert_eq!(light.r(), 205);
        assert!(light.r() > light.b() && light.b() > light.g());
        assert_eq!(as_light(Color32::BLACK), Color32::BLACK);
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        // WCAG contrast: 4.5 for body text, 3 for large text and hints.
        fn luminance(color: Color32) -> f32 {
            let channel = |value: u8| {
                let c = value as f32 / 255.0;
                if c <= 0.03928 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
        }
        fn contrast(a: Color32, b: Color32) -> f32 {
            let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
            a.max(b) / a.min(b)
        }
        for surface in [NIGHT, BOARD, WELL, RAISED] {
            assert!(contrast(TEXT, surface) >= 7.0);
            assert!(
                contrast(INK_WASH, surface) >= 4.5,
                "secondary text on {surface:?}"
            );
            assert!(contrast(FADED, surface) >= 3.0, "hints on {surface:?}");
        }
        assert!(contrast(ON_GILT, GILT) >= 4.5);
        assert!(contrast(PAPER, DANGER) >= 4.5);
        for status in Status::ALL {
            assert!(contrast(status_color(status), NIGHT) >= 4.5, "{status:?}");
        }
        for cloth in CLOTHS {
            assert!(contrast(FOIL, cloth) >= 3.0, "lettering on {cloth:?}");
        }
    }
}
