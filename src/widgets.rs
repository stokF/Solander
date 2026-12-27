//! Small custom widgets: status pills, star ratings and covers (real ones, and
//! the cloth-bound stand-ins for items without art), plus the date wording
//! used around the app.

use eframe::egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Image, Mesh, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, text::LayoutJob, vec2,
};
use jiff::civil::Date;

use crate::{
    model::{Item, MAX_RATING, MediaKind, Status},
    theme::{self, FOIL, GILT},
};

const STAR_GAP: f32 = 2.0;
const EMPTY_STAR: Color32 = Color32::from_rgb(0x3A, 0x44, 0x59);
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A pill with a coloured dot and the status name.
pub fn status_chip(ui: &mut Ui, status: Status) -> Response {
    let color = theme::status_color(status);
    let galley = ui
        .painter()
        .layout_no_wrap(status.label().to_owned(), theme::medium(12.5), color);
    let size = vec2(galley.size().x + 31.0, galley.size().y + 6.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = CornerRadius::same((size.y / 2.0) as u8);
        painter.rect_filled(rect, radius, theme::faded(color, 0.13));
        painter.circle_filled(pos2(rect.left() + 12.0, rect.center().y), 3.0, color);
        painter.galley(
            pos2(rect.left() + 21.0, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
    }
    response
}

/// A status you can pick, as a pill that lights up in the status colour when chosen.
pub fn status_option(ui: &mut Ui, status: Status, selected: bool) -> Response {
    let color = theme::status_color(status);
    let text = if selected { color } else { theme::INK_WASH };
    let galley = ui
        .painter()
        .layout_no_wrap(status.label().to_owned(), theme::medium(13.0), text);
    let size = vec2(galley.size().x + 36.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = CornerRadius::same(14);
        let (fill, stroke) = if selected {
            (theme::faded(color, 0.16), theme::faded(color, 0.6))
        } else if response.hovered() {
            (theme::RAISED, theme::RULE)
        } else {
            (Color32::TRANSPARENT, theme::RULE)
        };
        painter.rect(
            rect,
            radius,
            fill,
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        painter.circle_filled(pos2(rect.left() + 14.0, rect.center().y), 3.5, color);
        painter.galley(
            pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0),
            galley,
            text,
        );
        theme::focus_ring(ui, &response, rect);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn stars_size(height: f32) -> Vec2 {
    vec2(height * 5.0 + STAR_GAP * 4.0, height)
}

/// Read-only stars for a half-star rating.
pub fn rating_stars(ui: &mut Ui, rating: Option<u8>, height: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(stars_size(height), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_stars(ui.painter(), rect, rating.unwrap_or(0), GILT);
    }
    response
}

/// Clickable stars. Click the left half of a star for a half star;
/// click the current rating again to clear it.
pub fn rating_picker(ui: &mut Ui, rating: &mut Option<u8>, height: f32) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(stars_size(height), Sense::click());
    let hovered = response.hover_pos().map(|pos| rating_at(rect, pos.x));
    if response.clicked()
        && let Some(value) = response
            .interact_pointer_pos()
            .map(|pos| rating_at(rect, pos.x))
    {
        *rating = if *rating == Some(value) {
            None
        } else {
            Some(value)
        };
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let (value, color) = match hovered {
            Some(value) => (value, theme::GILT_BRIGHT),
            None => (rating.unwrap_or(0), GILT),
        };
        paint_stars(ui.painter(), rect, value, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// The rating (1 to 10 half stars) for a pointer at `x` over stars drawn in `rect`.
fn rating_at(rect: Rect, x: f32) -> u8 {
    let height = rect.height();
    let step = height + STAR_GAP;
    let position = ((x - rect.left()) / step).clamp(0.0, 4.999);
    let star = position.floor();
    let across = (position - star) * step / height;
    let half_stars = star as u8 * 2 + if across < 0.5 { 1 } else { 2 };
    half_stars.clamp(1, MAX_RATING)
}

pub fn paint_stars(painter: &Painter, rect: Rect, value: u8, filled: Color32) {
    let size = rect.height();
    for i in 0..5u8 {
        let left = rect.left() + i as f32 * (size + STAR_GAP);
        let cell = Rect::from_min_size(pos2(left, rect.top()), Vec2::splat(size));
        // Nudged down a touch so the star looks centred rather than measures centred.
        let center = cell.center() + vec2(0.0, size * 0.04);
        let radius = size * 0.5 - 0.5;
        painter.extend(star_shapes(center, radius, EMPTY_STAR));
        match value.saturating_sub(i * 2).min(2) {
            2 => painter.extend(star_shapes(center, radius, filled)),
            1 => painter
                .with_clip_rect(cell.with_max_x(cell.center().x))
                .extend(star_shapes(center, radius, filled)),
            _ => {}
        }
    }
}

fn star_shapes(center: Pos2, radius: f32, color: Color32) -> [Shape; 2] {
    let points: [Pos2; 10] = std::array::from_fn(|i| {
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let distance = if i % 2 == 0 { radius } else { radius * 0.48 };
        center + vec2(angle.cos(), angle.sin()) * distance
    });
    // A star isn't convex, so fill it as a fan of triangles from the centre,
    // then trace a thin outline in the same colour to smooth the edges.
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for point in points {
        mesh.colored_vertex(point, color);
    }
    for i in 0..10u32 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
    }
    [
        Shape::mesh(mesh),
        Shape::closed_line(points.to_vec(), Stroke::new(1.0, color)),
    ]
}

/// What to bind a stand-in cover with.
pub struct Binding<'a> {
    pub title: &'a str,
    pub creator: &'a str,
    pub kind: MediaKind,
}

impl<'a> From<&'a Item> for Binding<'a> {
    fn from(item: &'a Item) -> Self {
        Self {
            title: &item.title,
            creator: &item.creator,
            kind: item.kind,
        }
    }
}

/// A cover: the art when there is some, otherwise a cloth binding.
pub fn paint_cover(
    ui: &Ui,
    rect: Rect,
    binding: Binding<'_>,
    texture: Option<&TextureHandle>,
    radius: u8,
) {
    match texture {
        Some(texture) => paint_image(ui, rect, texture, radius),
        None => paint_bound_cover(ui.painter(), rect, &binding, radius),
    }
}

/// A stand-in for missing art, bound like a hardback: cloth picked from the
/// title, a hinge near the spine, and the title stamped in gilt inside a
/// ruled frame, with the kind's icon at the foot. Small sizes get just a
/// gilt initial.
pub fn paint_bound_cover(painter: &Painter, rect: Rect, binding: &Binding<'_>, radius: u8) {
    let cloth = theme::cloth_color(binding.title);
    let corners = CornerRadius::same(radius);
    painter.rect_filled(rect, corners, cloth);
    // A faint sheen on the upper board.
    let upper = Rect::from_min_max(
        rect.min,
        pos2(rect.right(), rect.top() + rect.height() * 0.45),
    );
    let upper_corners = CornerRadius {
        nw: radius,
        ne: radius,
        sw: 0,
        se: 0,
    };
    painter.rect_filled(upper, upper_corners, Color32::from_white_alpha(7));

    let width = rect.width();
    let hinge = rect.left() + (width * 0.08).max(3.0);
    painter.line_segment(
        [
            pos2(hinge, rect.top() + 1.0),
            pos2(hinge, rect.bottom() - 1.0),
        ],
        Stroke::new(1.0, Color32::from_black_alpha(70)),
    );
    painter.line_segment(
        [
            pos2(hinge + 1.0, rect.top() + 1.0),
            pos2(hinge + 1.0, rect.bottom() - 1.0),
        ],
        Stroke::new(1.0, Color32::from_white_alpha(12)),
    );

    let inset = (width * 0.08).max(3.0);
    let frame = Rect::from_min_max(
        pos2(hinge + inset * 0.8, rect.top() + inset),
        pos2(rect.right() - inset, rect.bottom() - inset),
    );
    painter.rect_stroke(
        frame,
        CornerRadius::same(1),
        Stroke::new(
            1.0,
            theme::faded(FOIL, if width < 60.0 { 0.35 } else { 0.5 }),
        ),
        StrokeKind::Inside,
    );

    if width < 60.0 {
        painter.text(
            frame.center(),
            Align2::CENTER_CENTER,
            initial(binding.title),
            theme::serif((width * 0.48).max(11.0)),
            FOIL,
        );
        return;
    }

    let size = (width * 0.115).clamp(10.0, 20.0);
    let mut title = LayoutJob::simple(
        binding.title.to_owned(),
        theme::serif(size),
        FOIL,
        frame.width() - 10.0,
    );
    title.halign = Align::Center;
    title.wrap.max_rows = 4;
    let title = painter.layout_job(title);
    let title_top = frame.top() + frame.height() * 0.2;
    let title_bottom = title_top + title.size().y;
    painter.galley(pos2(frame.center().x, title_top), title, FOIL);

    if !binding.creator.is_empty() && width >= 90.0 {
        let rule_y = title_bottom + size * 0.55;
        painter.line_segment(
            [
                pos2(frame.center().x - 9.0, rule_y),
                pos2(frame.center().x + 9.0, rule_y),
            ],
            Stroke::new(1.0, theme::faded(FOIL, 0.6)),
        );
        let mut creator = LayoutJob::simple(
            binding.creator.to_owned(),
            theme::medium((width * 0.068).clamp(9.0, 12.5)),
            theme::faded(FOIL, 0.85),
            frame.width() - 12.0,
        );
        creator.halign = Align::Center;
        creator.wrap.max_rows = 2;
        painter.galley(
            pos2(frame.center().x, rule_y + size * 0.4),
            painter.layout_job(creator),
            FOIL,
        );
    }

    painter.text(
        pos2(frame.center().x, frame.bottom() - inset * 0.7),
        Align2::CENTER_BOTTOM,
        theme::kind_icon(binding.kind),
        theme::body((width * 0.095).clamp(11.0, 17.0)),
        theme::faded(FOIL, 0.75),
    );
}

/// The status dot in the corner and, when there's a known total, a progress
/// bar along the foot. Drawn over covers in the poster wall.
pub fn paint_poster_marks(painter: &Painter, rect: Rect, item: &Item) {
    let color = theme::status_color(item.status);
    let dot = pos2(rect.right() - 12.0, rect.top() + 12.0);
    painter.circle_filled(dot, 6.5, Color32::from_black_alpha(110));
    painter.circle_filled(dot, 4.5, color);

    if let Some(fraction) = item.progress_fraction() {
        let track = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.bottom() - 10.0),
            pos2(rect.right() - 8.0, rect.bottom() - 6.0),
        );
        painter.rect_filled(track, CornerRadius::same(2), Color32::from_black_alpha(140));
        let done = track.with_max_x(track.left() + track.width() * fraction);
        painter.rect_filled(done, CornerRadius::same(2), color);
    }
}

/// Draws a cover image into `rect` with rounded corners.
pub fn paint_image(ui: &Ui, rect: Rect, texture: &TextureHandle, radius: u8) {
    Image::from_texture(texture)
        .corner_radius(CornerRadius::same(radius))
        .paint_at(ui, rect);
}

/// Four cloth-bound books on a shelf, matching the app icon. Shown when the library is empty.
pub fn shelf_illustration(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(124.0, 92.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let shelf_y = rect.bottom() - 8.0;
        let shelf = Rect::from_min_max(
            pos2(rect.left(), shelf_y),
            pos2(rect.right(), shelf_y + 4.0),
        );
        painter.rect_filled(shelf, CornerRadius::same(2), theme::RULE);
        let spines = [
            (14.0, 56.0, 19.0, "Dune"),
            (36.0, 74.0, 22.0, "Arrival"),
            (61.0, 48.0, 17.0, "Severance"),
            (81.0, 64.0, 21.0, "Hades"),
        ];
        for (x, height, width, title) in spines {
            let spine = Rect::from_min_max(
                pos2(rect.left() + x, shelf_y - height),
                pos2(rect.left() + x + width, shelf_y),
            );
            painter.rect_filled(spine, CornerRadius::same(2), theme::cloth_color(title));
            for band_y in [spine.top() + 8.0, spine.bottom() - 10.0] {
                painter.line_segment(
                    [
                        pos2(spine.left() + 3.0, band_y),
                        pos2(spine.right() - 3.0, band_y),
                    ],
                    Stroke::new(1.5, theme::faded(FOIL, 0.8)),
                );
            }
        }
    }
    response
}

/// The first letter or digit of a title, for the smallest stand-in covers.
pub fn initial(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().collect();
    let is_minor = |word: &&str| {
        let bare: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
        matches!(bare.to_lowercase().as_str(), "the" | "a" | "an" | "")
    };
    words
        .iter()
        .find(|word| !is_minor(word))
        .or(words.first())
        .and_then(|word| word.chars().find(|c| c.is_alphanumeric()))
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

/// "20 Dec 2026".
pub fn format_date(date: Date) -> String {
    format!("{} {} {}", date.day(), month_name(date), date.year())
}

fn month_name(date: Date) -> &'static str {
    MONTHS[(date.month() - 1) as usize]
}

/// "Today", "3 days ago", "2 weeks ago", "4 Nov", or "Nov 2024" for older dates.
pub fn relative_date(date: Date, today: Date) -> String {
    let days = today.duration_since(date).as_secs() / 86_400;
    match days {
        ..0 => format_date(date),
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        2..=6 => format!("{days} days ago"),
        7..=13 => "1 week ago".to_owned(),
        14..=27 => format!("{} weeks ago", days / 7),
        _ if date.year() == today.year() => format!("{} {}", date.day(), month_name(date)),
        _ => format!("{} {}", month_name(date), date.year()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn rating_follows_the_pointer_in_half_stars() {
        let rect = Rect::from_min_size(Pos2::ZERO, stars_size(20.0));
        assert_eq!(rating_at(rect, 1.0), 1);
        assert_eq!(rating_at(rect, 15.0), 2);
        assert_eq!(rating_at(rect, 22.0 + 4.0), 3);
        assert_eq!(rating_at(rect, rect.right() - 1.0), 10);
        assert_eq!(rating_at(rect, -50.0), 1);
        assert_eq!(rating_at(rect, 500.0), 10);
    }

    #[test]
    fn initials_skip_little_words() {
        assert_eq!(initial("The Cuckoo's Egg"), "C");
        assert_eq!(initial("Baldur's Gate 3"), "B");
        assert_eq!(initial("dune"), "D");
        assert_eq!(initial("A"), "A");
        assert_eq!(initial("2001: A Space Odyssey"), "2");
        assert_eq!(initial(""), "");
    }

    #[test]
    fn dates_read_naturally() {
        let today = date(2026, 12, 20);
        assert_eq!(format_date(today), "20 Dec 2026");
        assert_eq!(relative_date(today, today), "Today");
        assert_eq!(relative_date(date(2026, 12, 19), today), "Yesterday");
        assert_eq!(relative_date(date(2026, 12, 15), today), "5 days ago");
        assert_eq!(relative_date(date(2026, 12, 10), today), "1 week ago");
        assert_eq!(relative_date(date(2026, 11, 29), today), "3 weeks ago");
        assert_eq!(relative_date(date(2026, 3, 4), today), "4 Mar");
        assert_eq!(relative_date(date(2024, 11, 4), today), "Nov 2024");
        assert_eq!(relative_date(date(2027, 1, 2), today), "2 Jan 2027");
    }
}
