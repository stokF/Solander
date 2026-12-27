//! The stats page: your year on a shelf, with a spine for everything you
//! finished, then how you rated things and your favourites.

use eframe::egui::{
    self, Align, Align2, CornerRadius, CursorIcon, Frame, Label, Layout, Margin, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};
use jiff::civil::Date;

use crate::{
    cover_art::CoverArt,
    model::{Item, MediaKind},
    stats::{self, Bar, Span, Stats},
    theme::{self, FADED, FOIL, INK_WASH, PAPER, Segment, TEXT},
    views::ViewAction,
    widgets::{self, Binding},
};

/// The page reads best at book width, not stretched across a wide window.
const MAX_WIDTH: f32 = 1000.0;
const SHELF_HEIGHT: f32 = 150.0;

pub fn stats_page(
    ui: &mut Ui,
    items: &[Item],
    stats: &Stats,
    span: &mut Span,
    today: Date,
    mut art: Option<&mut CoverArt>,
) -> ViewAction {
    let mut action = ViewAction::None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::new()
            .inner_margin(Margin {
                left: 32,
                right: 32,
                top: 24,
                bottom: 36,
            })
            .show(ui, |ui| {
                let width = ui.available_width().min(MAX_WIDTH);
                let indent = ((ui.available_width() - width) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        header(ui, stats, span, today);
                        ui.add_space(26.0);
                        if let Some(id) = shelf_section(ui, items, stats, width) {
                            action = ViewAction::Open(id);
                        }
                        if stats.finished() > 0 {
                            ui.add_space(30.0);
                            if let Some(id) = lower_section(ui, items, stats, width, &mut art) {
                                action = ViewAction::Open(id);
                            }
                        }
                    });
                });
            });
    });
    action
}

/// The year in large type, the years to choose from, and a sentence about it.
fn header(ui: &mut Ui, stats: &Stats, span: &mut Span, today: Date) {
    ui.horizontal(|ui| {
        let title = span
            .year(today)
            .map_or_else(|| "All time".to_owned(), |year| year.to_string());
        ui.label(RichText::new(title).font(theme::serif(36.0)).color(PAPER));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Right to left, so listed from the far end: all time, then the
            // years oldest to newest.
            let mut choices: Vec<(Span, String)> = vec![(Span::Ever, "All time".to_owned())];
            for &year in stats.years.iter().take(6).rev() {
                let value = if year == today.year() {
                    Span::ThisYear
                } else {
                    Span::Year(year)
                };
                choices.push((value, year.to_string()));
            }
            // A chosen year with nothing in it still shows, so it can be left.
            if !choices.iter().any(|(value, _)| value == span)
                && let Some(year) = span.year(today)
            {
                choices.insert(1, (*span, year.to_string()));
            }
            let segments: Vec<Segment<'_, Span>> = choices
                .iter()
                .map(|(value, label)| Segment::new(*value, label))
                .collect();
            theme::segmented(ui, span, &segments);
        });
    });
    ui.add_space(6.0);
    ui.add(
        Label::new(
            RichText::new(stats::summary(stats, *span, today))
                .font(theme::body(15.0))
                .color(TEXT),
        )
        .wrap(),
    );
}

/// The shelf: a section for each month (or year), a spine for each finish.
fn shelf_section(ui: &mut Ui, items: &[Item], stats: &Stats, width: f32) -> Option<i64> {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("On the shelf")
                .font(theme::medium(15.0))
                .color(PAPER),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for kind in MediaKind::ALL.into_iter().rev() {
                let used = stats
                    .bars
                    .iter()
                    .any(|bar| bar.counts[kind_index(kind)] > 0);
                if !used {
                    continue;
                }
                ui.label(
                    RichText::new(kind.plural())
                        .font(theme::body(12.5))
                        .color(INK_WASH),
                );
                let (swatch, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter()
                    .rect_filled(swatch, CornerRadius::same(2), theme::kind_color(kind));
                ui.add_space(8.0);
            }
        });
    });
    ui.add_space(10.0);
    shelf(ui, items, &stats.bars, width)
}

fn kind_index(kind: MediaKind) -> usize {
    MediaKind::ALL
        .iter()
        .position(|&other| other == kind)
        .unwrap_or(0)
}

/// Books stand tallest, then shows, films and games, each a little
/// different so the shelf doesn't look ruled.
fn spine_height(item: &Item) -> f32 {
    let base = match item.kind {
        MediaKind::Book => 84.0,
        MediaKind::Show => 76.0,
        MediaKind::Film => 70.0,
        MediaKind::Game => 64.0,
    };
    let wobble = item.title.bytes().fold(0u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(u32::from(byte))
    }) % 13;
    base + wobble as f32 - 6.0
}

fn shelf(ui: &mut Ui, items: &[Item], bars: &[Bar], width: f32) -> Option<i64> {
    let (rect, response) = ui.allocate_exact_size(vec2(width, SHELF_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) || bars.is_empty() {
        return None;
    }
    let painter = ui.painter_at(rect.expand(2.0));
    let shelf_y = rect.bottom() - 26.0;
    let board = Rect::from_min_max(
        pos2(rect.left(), shelf_y),
        pos2(rect.right(), shelf_y + 5.0),
    );
    painter.rect_filled(board, CornerRadius::same(2), theme::RULE);
    painter.line_segment(
        [pos2(rect.left(), shelf_y), pos2(rect.right(), shelf_y)],
        Stroke::new(1.0, theme::faded(FOIL, 0.55)),
    );

    let slot = width / bars.len() as f32;
    let pointer = response.hover_pos();
    let mut hovered: Option<(usize, Date, Rect)> = None;
    for (at, bar) in bars.iter().enumerate() {
        let left = rect.left() + slot * at as f32;
        painter.text(
            pos2(left + slot / 2.0, shelf_y + 10.0),
            Align2::CENTER_TOP,
            &bar.label,
            theme::body(11.5),
            FADED,
        );
        let count = bar.spines.len();
        if count == 0 {
            continue;
        }
        // As many spines as fit, thinner as the month fills up.
        let room = slot - 12.0;
        let gap = 1.5;
        let thickness = ((room + gap) / count as f32 - gap).clamp(2.0, 18.0);
        let fits = (((room + gap) / (thickness + gap)).floor() as usize).max(1);
        let shown = count.min(fits);
        let used = shown as f32 * (thickness + gap) - gap;
        let mut x = left + (slot - used) / 2.0;
        let mut tallest: f32 = 0.0;
        for &(index, day) in bar.spines.iter().take(shown) {
            let item = &items[index];
            tallest = tallest.max(spine_height(item));
            let spine = Rect::from_min_max(
                pos2(x, shelf_y - spine_height(item)),
                pos2(x + thickness, shelf_y),
            );
            let radius = if thickness > 6.0 { 2 } else { 1 };
            painter.rect_filled(
                spine,
                CornerRadius::same(radius),
                theme::cloth_color(&item.title),
            );
            // A band of the kind's colour at the head, gilt at the foot.
            let band_height = if thickness > 6.0 { 3.0 } else { 4.0 };
            let head = Rect::from_min_max(
                pos2(
                    spine.left(),
                    spine.top() + if thickness > 6.0 { 7.0 } else { 0.0 },
                ),
                pos2(
                    spine.right(),
                    spine.top() + if thickness > 6.0 { 7.0 } else { 0.0 } + band_height,
                ),
            );
            painter.rect_filled(head, CornerRadius::ZERO, theme::kind_color(item.kind));
            if thickness > 6.0 {
                painter.line_segment(
                    [
                        pos2(spine.left() + 2.0, spine.bottom() - 10.0),
                        pos2(spine.right() - 2.0, spine.bottom() - 10.0),
                    ],
                    Stroke::new(1.0, theme::faded(FOIL, 0.7)),
                );
            }
            let target = spine.expand2(vec2(gap / 2.0, 0.0));
            if pointer.is_some_and(|point| target.contains(point)) {
                hovered = Some((index, day, spine));
            }
            x += thickness + gap;
        }
        // A count once there's more than one, just above the tallest.
        if count > 1 {
            let label = if shown < count {
                format!("{count}, {} not shown", count - shown)
            } else {
                count.to_string()
            };
            painter.text(
                pos2(left + slot / 2.0, shelf_y - tallest - 5.0),
                Align2::CENTER_BOTTOM,
                label,
                theme::body(11.0),
                FADED,
            );
        }
    }

    let clicked = response.clicked();
    let (index, day, spine) = hovered?;
    let item = &items[index];
    painter.rect_stroke(
        spine.expand(1.0),
        CornerRadius::same(2),
        Stroke::new(1.5, PAPER),
        egui::StrokeKind::Outside,
    );
    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    let finished = widgets::format_date(day);
    response.on_hover_ui_at_pointer(|ui| {
        ui.label(
            RichText::new(&item.title)
                .font(theme::medium(13.5))
                .color(PAPER),
        );
        ui.label(
            RichText::new(format!("{}, finished {finished}", item.kind.label()))
                .font(theme::body(12.5))
                .color(INK_WASH),
        );
    });
    clicked.then_some(item.id).flatten()
}

/// How you rated things, and your favourites, side by side when there's room.
fn lower_section(
    ui: &mut Ui,
    items: &[Item],
    stats: &Stats,
    width: f32,
    art: &mut Option<&mut CoverArt>,
) -> Option<i64> {
    let side_by_side = width >= 720.0;
    let column = if side_by_side {
        (width - 40.0) / 2.0
    } else {
        width
    };
    let mut opened = None;
    let mut draw = |ui: &mut Ui| {
        ui.vertical(|ui| {
            ui.set_width(column);
            ratings(ui, stats, column);
        });
        if !side_by_side {
            ui.add_space(26.0);
        }
        ui.vertical(|ui| {
            ui.set_width(column);
            opened = favourites(ui, items, stats, column, art);
        });
    };
    if side_by_side {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 40.0;
            draw(ui);
        });
    } else {
        ui.vertical(&mut draw);
    }
    opened
}

fn section_heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::medium(15.0)).color(PAPER));
    ui.add_space(10.0);
}

fn ratings(ui: &mut Ui, stats: &Stats, width: f32) {
    section_heading(ui, "How you rated them");
    let Some(average) = stats.average_rating() else {
        ui.label(RichText::new("Rate what you finish and the spread shows here.").color(INK_WASH));
        return;
    };
    let height = 96.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height + 22.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let most = stats.ratings.iter().copied().max().unwrap_or(1).max(1);
    let slot = width / 10.0;
    let bottom = rect.top() + height;
    for (at, &count) in stats.ratings.iter().enumerate() {
        let left = rect.left() + slot * at as f32;
        let bar_height = if count == 0 {
            2.0
        } else {
            ((height - 18.0) * count as f32 / most as f32).max(4.0)
        };
        let bar = Rect::from_min_max(
            pos2(left + slot * 0.2, bottom - bar_height),
            pos2(left + slot * 0.8, bottom),
        );
        let color = if count == 0 { theme::RULE } else { theme::GILT };
        painter.rect_filled(bar, CornerRadius::same(2), color);
        if count > 0 {
            painter.text(
                pos2(bar.center().x, bar.top() - 3.0),
                Align2::CENTER_BOTTOM,
                count.to_string(),
                theme::body(11.0),
                INK_WASH,
            );
        }
        let stars = at + 1;
        let label = match (stars / 2, stars % 2) {
            (0, _) => "½".to_owned(),
            (whole, 0) => whole.to_string(),
            (whole, _) => format!("{whole}½"),
        };
        painter.text(
            pos2(bar.center().x, bottom + 6.0),
            Align2::CENTER_TOP,
            label,
            theme::body(11.5),
            FADED,
        );
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new(format!("{average:.1} stars on average"))
            .font(theme::body(13.0))
            .color(INK_WASH),
    );
}

fn favourites(
    ui: &mut Ui,
    items: &[Item],
    stats: &Stats,
    width: f32,
    art: &mut Option<&mut CoverArt>,
) -> Option<i64> {
    section_heading(ui, "Favourites");
    if stats.favourites.is_empty() {
        ui.label(RichText::new("Your best-rated finishes show here.").color(INK_WASH));
        return None;
    }
    let mut opened = None;
    for &index in &stats.favourites {
        let item = &items[index];
        let (rect, response) = ui.allocate_exact_size(vec2(width, 56.0), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(8), theme::RAISED);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let cover = Rect::from_min_size(rect.left_top() + vec2(8.0, 6.0), vec2(30.0, 44.0));
        let texture = art.as_deref_mut().and_then(|art| art.texture(item));
        widgets::paint_cover(ui, cover, Binding::from(item), texture.as_ref(), 3);
        let text_left = cover.right() + 14.0;
        let painter = ui.painter_at(rect);
        let mut title = egui::text::LayoutJob::simple_singleline(
            item.title.clone(),
            theme::medium(14.0),
            PAPER,
        );
        title.wrap = egui::text::TextWrapping::truncate_at_width(rect.right() - text_left - 8.0);
        let title = painter.layout_job(title);
        painter.galley(pos2(text_left, rect.top() + 9.0), title, PAPER);
        let stars = Rect::from_min_size(
            pos2(text_left, rect.top() + 32.0),
            widgets::stars_size(13.0),
        );
        widgets::paint_stars(&painter, stars, item.rating.unwrap_or(0), theme::GILT);
        painter.text(
            pos2(stars.right() + 10.0, stars.center().y),
            Align2::LEFT_CENTER,
            item.kind.label(),
            theme::body(12.0),
            FADED,
        );
        if response.clicked() {
            opened = item.id;
        }
    }
    opened
}
