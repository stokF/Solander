//! The library views (table, cards and poster wall), the sidebar, and the
//! empty and error screens.

use std::path::Path;

use eframe::egui::{
    Align, Align2, Button, Color32, CornerRadius, CursorIcon, Label, Layout, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, Vec2, pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};
use egui_extras::{Column, TableBuilder};
use jiff::civil::Date;

use crate::{
    cover_art::CoverArt,
    import::Source,
    model::{Item, MediaKind, Status, format_rating},
    platform,
    query::{self, Filter, SortKey},
    theme::{self, FADED, GILT, INK_WASH, PAPER, TEXT, icon},
    widgets::{self, Binding},
};

pub enum ViewAction {
    None,
    Open(i64),
    Sort(SortKey),
    /// Log one more episode or hour.
    Step(i64),
    /// Log finishing it again today.
    FinishAgain(i64),
    SetStatus(i64, Status),
    Delete(i64),
    /// A kind's backlog in its new order.
    Reorder(MediaKind, Vec<i64>),
    /// Add a new item of this kind.
    New(MediaKind),
}

/// The right-click menu on an item: quick changes without opening it. In the
/// backlog, `backlog` is the item's whole backlog, for moving it to either end.
fn item_menu(response: &Response, item: &Item, action: &mut ViewAction, backlog: Option<&[i64]>) {
    let Some(id) = item.id else {
        return;
    };
    response.context_menu(|ui| {
        ui.set_min_width(220.0);
        let entry = |glyph: &str, label: &str| Button::new(format!("{glyph}   {label}"));
        if ui.add(entry(icon::PENCIL, "Open")).clicked() {
            *action = ViewAction::Open(id);
            ui.close();
        }
        if let Some(unit) = item.step_unit() {
            let log = ui
                .add_enabled(
                    item.can_step(),
                    entry(icon::PLUS, &format!("Add an {unit}")),
                )
                .on_disabled_hover_text("Already at the last one");
            if log.clicked() {
                *action = ViewAction::Step(id);
                ui.close();
            }
        }
        if item.status == Status::Finished
            && ui
                .add(entry(
                    icon::REFRESH,
                    &format!("{} today", item.kind.again_label()),
                ))
                .clicked()
        {
            *action = ViewAction::FinishAgain(id);
            ui.close();
        }
        if let Some(order) = backlog
            && order.len() > 1
        {
            let position = order.iter().position(|&other| other == id);
            ui.separator();
            if ui
                .add_enabled(position != Some(0), entry(icon::TO_TOP, "Move to top"))
                .clicked()
            {
                *action = ViewAction::Reorder(item.kind, query::moved(order, id, 0));
                ui.close();
            }
            let last = order.len() - 1;
            if ui
                .add_enabled(
                    position != Some(last),
                    entry(icon::TO_BOTTOM, "Move to bottom"),
                )
                .clicked()
            {
                *action = ViewAction::Reorder(item.kind, query::moved(order, id, order.len()));
                ui.close();
            }
        }
        ui.separator();
        for status in Status::ALL
            .into_iter()
            .filter(|&status| status != item.status)
        {
            let label = format!("Mark as {}", status.label().to_lowercase());
            let mut job = LayoutJob::default();
            job.append(
                "\u{25CF}",
                0.0,
                TextFormat::simple(theme::body(11.0), theme::status_color(status)),
            );
            job.append(&label, 12.0, TextFormat::simple(theme::body(14.0), TEXT));
            if ui.add(Button::new(job)).clicked() {
                *action = ViewAction::SetStatus(id, status);
                ui.close();
            }
        }
        ui.separator();
        let delete =
            Button::new(RichText::new(format!("{}   Delete...", icon::TRASH)).color(theme::ROSE));
        if ui.add(delete).clicked() {
            *action = ViewAction::Delete(id);
            ui.close();
        }
    });
}

pub enum EmptyAction {
    None,
    Add,
    Samples,
    Import(Source),
}

/// The item's cover texture, if covers are on and it has loaded.
fn texture_for(art: &mut Option<&mut CoverArt>, item: &Item) -> Option<TextureHandle> {
    art.as_deref_mut().and_then(|art| art.texture(item))
}

/// The colour of light an item's cover casts: from its art, or its cloth.
fn light_for(art: &Option<&mut CoverArt>, item: &Item) -> Color32 {
    art.as_deref()
        .and_then(|art| art.light(item))
        .unwrap_or_else(|| theme::as_light(theme::cloth_color(&item.title)))
}

/// `reveal` is a position in `visible` to scroll into view.
#[allow(clippy::too_many_arguments)]
pub fn table(
    ui: &mut Ui,
    items: &[Item],
    visible: &[usize],
    selected: Option<i64>,
    filter: &Filter,
    today: Date,
    reveal: Option<usize>,
    mut art: Option<&mut CoverArt>,
) -> ViewAction {
    let mut action = ViewAction::None;
    let mut builder = TableBuilder::new(ui);
    if let Some(row) = reveal {
        builder = builder.scroll_to_row(row, None);
    }
    builder
        .id_salt("library_table")
        .striped(false)
        .sense(Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::exact(34.0))
        .column(Column::remainder().at_least(220.0).clip(true))
        .column(Column::exact(52.0))
        .column(Column::exact(118.0))
        .column(Column::exact(96.0))
        .column(Column::exact(156.0))
        .column(Column::exact(96.0))
        .header(32.0, |mut header| {
            header.col(|_| {});
            header.col(|ui| sort_header(ui, "Title", SortKey::Title, filter, &mut action));
            header.col(|ui| sort_header(ui, "Year", SortKey::Year, filter, &mut action));
            header.col(|ui| plain_header(ui, "Status"));
            header.col(|ui| sort_header(ui, "Rating", SortKey::Rating, filter, &mut action));
            header.col(|ui| plain_header(ui, "Progress"));
            header.col(|ui| sort_header(ui, "Updated", SortKey::Updated, filter, &mut action));
        })
        .body(|body| {
            body.rows(46.0, visible.len(), |mut row| {
                let item = &items[visible[row.index()]];
                let is_selected = item.id.is_some() && item.id == selected;
                row.set_selected(is_selected);

                row.col(|ui| {
                    let cell = ui.max_rect();
                    if is_selected {
                        // A gilt mark at the row's edge, like a ribbon bookmark.
                        let mark = Rect::from_min_max(
                            pos2(cell.left() - 8.0, cell.top() - 6.0),
                            pos2(cell.left() - 5.0, cell.bottom() + 6.0),
                        );
                        ui.painter().rect_filled(mark, CornerRadius::same(1), GILT);
                    }
                    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 42.0), Sense::hover());
                    let texture = texture_for(&mut art, item);
                    widgets::paint_cover(ui, rect, Binding::from(item), texture.as_ref(), 3);
                    response.on_hover_text(item.kind.label());
                });
                row.col(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(
                            Label::new(
                                RichText::new(&item.title)
                                    .font(theme::semibold(14.5))
                                    .color(PAPER),
                            )
                            .truncate(),
                        );
                        if let Some(byline) = byline(item) {
                            ui.add(Label::new(byline).truncate());
                        }
                    });
                });
                row.col(|ui| {
                    if let Some(year) = item.year {
                        ui.label(RichText::new(year.to_string()).color(INK_WASH));
                    }
                });
                row.col(|ui| {
                    widgets::status_chip(ui, item.status);
                });
                row.col(|ui| {
                    if item.rating.is_some() {
                        widgets::rating_stars(ui, item.rating, 13.0);
                    }
                });
                row.col(|ui| progress(ui, item, 132.0));
                row.col(|ui| {
                    let updated =
                        widgets::relative_date(platform::local_date(item.updated_at), today);
                    ui.label(RichText::new(updated).color(FADED));
                });

                let response = row.response();
                if response.clicked()
                    && let Some(id) = item.id
                {
                    action = ViewAction::Open(id);
                }
                item_menu(&response, item, &mut action, None);
            });
        });
    action
}

/// A clickable column heading that shows the sort direction when active.
fn sort_header(ui: &mut Ui, label: &str, key: SortKey, filter: &Filter, action: &mut ViewAction) {
    let active = filter.sort == key;
    let mut job = LayoutJob::default();
    let color = if active { PAPER } else { FADED };
    job.append(label, 0.0, TextFormat::simple(theme::medium(12.5), color));
    if active {
        let arrow = if filter.descending {
            icon::ARROW_DOWN
        } else {
            icon::ARROW_UP
        };
        job.append(arrow, 5.0, TextFormat::simple(theme::body(12.5), GILT));
    }
    let response = ui
        .add(Label::new(job).sense(Sense::click()))
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Sort by this column");
    if response.clicked() {
        *action = ViewAction::Sort(key);
    }
}

fn plain_header(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).font(theme::medium(12.5)).color(FADED));
}

/// The creator, then the format or platform a little apart and quieter.
fn byline(item: &Item) -> Option<LayoutJob> {
    if item.creator.is_empty() && item.platform.is_empty() {
        return None;
    }
    let mut job = LayoutJob::default();
    if !item.creator.is_empty() {
        job.append(
            &item.creator,
            0.0,
            TextFormat::simple(theme::body(13.0), INK_WASH),
        );
    }
    if !item.platform.is_empty() {
        let gap = if item.creator.is_empty() { 0.0 } else { 10.0 };
        job.append(
            &item.platform,
            gap,
            TextFormat::simple(theme::body(13.0), FADED),
        );
    }
    Some(job)
}

/// "Frank Herbert, 1965"
fn creator_and_year(item: &Item) -> String {
    match (item.creator.is_empty(), item.year) {
        (false, Some(year)) => format!("{}, {year}", item.creator),
        (false, None) => item.creator.clone(),
        (true, Some(year)) => year.to_string(),
        (true, None) => String::new(),
    }
}

/// A thin bar with the numbers under it, or just the numbers when there's no total.
fn progress(ui: &mut Ui, item: &Item, width: f32) {
    let Some(text) = item.progress_text() else {
        return;
    };
    let label = RichText::new(text).font(theme::body(12.5)).color(INK_WASH);
    match item.progress_fraction() {
        Some(fraction) => {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let (rect, _) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(2), theme::RAISED);
                let done = rect.with_max_x(rect.left() + rect.width() * fraction);
                ui.painter().rect_filled(
                    done,
                    CornerRadius::same(2),
                    theme::status_color(item.status),
                );
                ui.label(label);
            });
        }
        None => {
            ui.label(label);
        }
    }
}

pub fn cards(
    ui: &mut Ui,
    items: &[Item],
    visible: &[usize],
    selected: Option<i64>,
    reveal: Option<usize>,
    mut art: Option<&mut CoverArt>,
) -> ViewAction {
    const GAP: f32 = 14.0;
    const MIN_WIDTH: f32 = 300.0;
    const HEIGHT: f32 = 144.0;

    let mut action = ViewAction::None;
    let available = ui.available_width() - 14.0;
    let per_row = (((available + GAP) / (MIN_WIDTH + GAP)).floor() as usize).max(1);
    let width = ((available - GAP * (per_row - 1) as f32) / per_row as f32).floor();
    let rows = visible.len().div_ceil(per_row);

    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, HEIGHT, rows, |ui, row_range| {
            if let Some(position) = reveal {
                scroll_to_row(ui, row_range.start, position / per_row, HEIGHT, GAP);
            }
            for row in row_range {
                ui.horizontal(|ui| {
                    for &index in visible.iter().skip(row * per_row).take(per_row) {
                        let item = &items[index];
                        let is_selected = item.id.is_some() && item.id == selected;
                        let texture = texture_for(&mut art, item);
                        let response = card(ui, item, vec2(width, HEIGHT), is_selected, texture);
                        if response.clicked()
                            && let Some(id) = item.id
                        {
                            action = ViewAction::Open(id);
                        }
                        item_menu(&response, item, &mut action, None);
                    }
                });
            }
        });
    action
}

fn card(
    ui: &mut Ui,
    item: &Item,
    size: Vec2,
    selected: bool,
    texture: Option<TextureHandle>,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let (fill, stroke) = if selected {
        (
            theme::mix(theme::BOARD, GILT, 0.06),
            Stroke::new(1.5, theme::faded(GILT, 0.85)),
        )
    } else if response.hovered() {
        (theme::BOARD, Stroke::new(1.0, theme::RULE_HOVER))
    } else {
        (theme::BOARD, Stroke::new(1.0, theme::RULE_FAINT))
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(12),
        fill,
        stroke,
        StrokeKind::Inside,
    );

    let inner = rect.shrink(14.0);
    let cover_rect =
        Rect::from_min_size(inner.min, vec2(inner.height() * 2.0 / 3.0, inner.height()));
    theme::cover_shadow(ui.painter(), cover_rect, 4);
    widgets::paint_cover(ui, cover_rect, Binding::from(item), texture.as_ref(), 4);

    // A child Ui paints inside the card without moving the row's layout cursor.
    let text_rect = Rect::from_min_max(pos2(cover_rect.right() + 14.0, inner.top()), inner.max);
    let mut text_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut text_ui;
    ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
    ui.add(
        Label::new(
            RichText::new(&item.title)
                .font(theme::serif(16.5))
                .color(PAPER),
        )
        .truncate(),
    );
    let byline = creator_and_year(item);
    if !byline.is_empty() {
        ui.add(Label::new(RichText::new(byline).color(INK_WASH)).truncate());
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        widgets::status_chip(ui, item.status);
        if item.rating.is_some() {
            ui.add_space(2.0);
            widgets::rating_stars(ui, item.rating, 12.0);
        }
    });
    ui.add_space(8.0);
    progress(ui, item, text_rect.width());
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Scrolls a grid drawn with `show_rows` so that row `target` is in view. It
/// works for rows that aren't drawn yet: rows are evenly spaced, so the first
/// drawn row's position gives every other row's.
fn scroll_to_row(ui: &Ui, first_drawn: usize, target: usize, height: f32, gap: f32) {
    let pitch = height + gap;
    let top = ui.max_rect().top() + (target as f32 - first_drawn as f32) * pitch;
    let row = Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(1.0, height));
    ui.scroll_to_rect(row.expand2(vec2(0.0, gap / 2.0)), None);
}

/// A wall of covers, for browsing by eye.
pub fn posters(
    ui: &mut Ui,
    items: &[Item],
    visible: &[usize],
    selected: Option<i64>,
    reveal: Option<usize>,
    mut art: Option<&mut CoverArt>,
) -> ViewAction {
    const GAP: f32 = 22.0;
    const MIN_WIDTH: f32 = 148.0;
    const CAPTION: f32 = 48.0;

    let mut action = ViewAction::None;
    let available = ui.available_width() - 14.0;
    let per_row = (((available + GAP) / (MIN_WIDTH + GAP)).floor() as usize).max(1);
    let width = ((available - GAP * (per_row - 1) as f32) / per_row as f32)
        .floor()
        .min(196.0);
    let cover_height = (width * 1.5).round();
    let rows = visible.len().div_ceil(per_row);

    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        cover_height + CAPTION,
        rows,
        |ui, row_range| {
            if let Some(position) = reveal {
                let height = cover_height + CAPTION;
                scroll_to_row(ui, row_range.start, position / per_row, height, GAP);
            }
            ui.add_space(6.0);
            for row in row_range {
                ui.horizontal(|ui| {
                    for &index in visible.iter().skip(row * per_row).take(per_row) {
                        let item = &items[index];
                        let is_selected = item.id.is_some() && item.id == selected;
                        let size = vec2(width, cover_height + CAPTION);
                        let texture = texture_for(&mut art, item);
                        let light = light_for(&art, item);
                        let response =
                            poster(ui, item, size, cover_height, is_selected, texture, light);
                        if response.clicked()
                            && let Some(id) = item.id
                        {
                            action = ViewAction::Open(id);
                        }
                        item_menu(&response, item, &mut action, None);
                    }
                });
            }
        },
    );
    action
}

fn poster(
    ui: &mut Ui,
    item: &Item,
    size: Vec2,
    cover_height: f32,
    selected: bool,
    texture: Option<TextureHandle>,
    light: Color32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let cover = Rect::from_min_size(rect.min, vec2(size.x, cover_height));
    let painter = ui.painter();
    if response.hovered() || selected {
        // Covers cast their own light when you point at them.
        theme::cover_halo(painter, cover, 6, light);
    }
    theme::cover_shadow(painter, cover, 6);
    widgets::paint_cover(ui, cover, Binding::from(item), texture.as_ref(), 6);
    widgets::paint_poster_marks(ui.painter(), cover, item);
    if selected {
        ui.painter().rect_stroke(
            cover.expand(4.0),
            CornerRadius::same(9),
            Stroke::new(2.0, GILT),
            StrokeKind::Outside,
        );
    }
    theme::focus_ring(ui, &response, cover);

    let caption = Rect::from_min_max(
        pos2(rect.left(), rect.top() + cover_height + 10.0),
        rect.max,
    );
    let mut caption_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(caption)
            .layout(Layout::top_down(Align::Min)),
    );
    caption_ui.spacing_mut().item_spacing.y = 4.0;
    caption_ui.add(
        Label::new(
            RichText::new(&item.title)
                .font(theme::semibold(14.0))
                .color(PAPER),
        )
        .truncate(),
    );
    if item.rating.is_some() {
        widgets::rating_stars(&mut caption_ui, item.rating, 12.0);
    } else {
        let color = theme::status_color(item.status);
        caption_ui.label(
            RichText::new(item.status.label())
                .font(theme::medium(12.5))
                .color(color),
        );
    }

    let mut details = item.title.clone();
    if let Some(year) = item.year {
        details.push_str(&format!(" ({year})"));
    }
    if !item.creator.is_empty() {
        details.push_str(&format!("\n{}", item.creator));
    }
    details.push_str(&format!("\n{}", item.status.label()));
    if let Some(progress) = item.progress_text() {
        details.push_str(&format!(", {progress}"));
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(details)
}

/// Navigation down the left: kinds, statuses and this year's totals.
/// Changes the filter directly; the caller re-filters when it changes.
pub fn sidebar(ui: &mut Ui, items: &[Item], filter: &mut Filter, today: Date) {
    ui.spacing_mut().item_spacing.y = 2.0;
    section_heading(ui, "Library");
    if nav_row(
        ui,
        filter.kind.is_none(),
        Marker::Icon(icon::LIBRARY),
        "All",
        items.len(),
    )
    .clicked()
    {
        filter.kind = None;
    }
    for kind in MediaKind::ALL {
        let count = items.iter().filter(|item| item.kind == kind).count();
        let marker = Marker::Icon(theme::kind_icon(kind));
        if nav_row(ui, filter.kind == Some(kind), marker, kind.plural(), count).clicked() {
            filter.kind = Some(kind);
        }
    }

    ui.add_space(14.0);
    section_heading(ui, "Status");
    let in_kind = |item: &&Item| filter.kind.is_none_or(|kind| kind == item.kind);
    let total = items.iter().filter(in_kind).count();
    if nav_row(
        ui,
        filter.status.is_none(),
        Marker::Ring,
        "Any status",
        total,
    )
    .clicked()
    {
        filter.status = None;
    }
    for status in Status::ALL {
        let count = items
            .iter()
            .filter(in_kind)
            .filter(|item| item.status == status)
            .count();
        let marker = Marker::Dot(theme::status_color(status));
        if nav_row(
            ui,
            filter.status == Some(status),
            marker,
            status.label(),
            count,
        )
        .clicked()
        {
            filter.status = Some(status);
        }
    }

    ui.add_space(14.0);
    let year = today.year();
    section_heading(ui, &format!("{year} so far"));
    let finished: Vec<&Item> = items
        .iter()
        .filter(|item| item.status == Status::Finished)
        .filter(|item| item.finished_on.is_some_and(|date| date.year() == year))
        .collect();
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(
            RichText::new(finished.len().to_string())
                .font(theme::serif(30.0))
                .color(PAPER),
        );
        ui.label(RichText::new("finished").color(INK_WASH));
    });
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.x = 5.0;
        for kind in MediaKind::ALL {
            let count = finished.iter().filter(|item| item.kind == kind).count();
            ui.label(RichText::new(theme::kind_icon(kind)).color(FADED))
                .on_hover_text(kind.plural());
            ui.label(RichText::new(count.to_string()).color(TEXT));
            ui.add_space(6.0);
        }
    });
    let ratings: Vec<u32> = finished
        .iter()
        .filter_map(|item| item.rating)
        .map(u32::from)
        .collect();
    if !ratings.is_empty() {
        let average = (ratings.iter().sum::<u32>() as f32 / ratings.len() as f32).round() as u8;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(RichText::new(icon::STAR).color(GILT));
            ui.label(
                RichText::new(format!("{} average rating", format_rating(average))).color(INK_WASH),
            );
        });
    }
}

enum Marker {
    Icon(&'static str),
    Dot(Color32),
    Ring,
}

fn section_heading(ui: &mut Ui, title: &str) {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(RichText::new(title).font(theme::medium(12.5)).color(FADED));
    });
    ui.add_space(4.0);
}

/// A full-width row with a marker, a label and a count, raised when selected.
fn nav_row(ui: &mut Ui, selected: bool, marker: Marker, label: &str, count: usize) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, CornerRadius::same(8), theme::RAISED);
        } else if response.hovered() {
            painter.rect_filled(
                rect,
                CornerRadius::same(8),
                theme::faded(theme::RAISED, 0.6),
            );
        }
        let y = rect.center().y;
        let x = rect.left() + 12.0;
        match marker {
            Marker::Icon(glyph) => {
                let color = if selected { GILT } else { INK_WASH };
                painter.text(
                    pos2(x + 7.0, y),
                    Align2::CENTER_CENTER,
                    glyph,
                    theme::body(16.0),
                    color,
                );
            }
            Marker::Dot(color) => {
                painter.circle_filled(pos2(x + 7.0, y), 4.0, color);
            }
            Marker::Ring => {
                painter.circle_stroke(pos2(x + 7.0, y), 4.0, Stroke::new(1.5, FADED));
            }
        }
        let text_color = if selected { PAPER } else { TEXT };
        let font = if selected {
            theme::medium(14.0)
        } else {
            theme::body(14.0)
        };
        painter.text(
            pos2(x + 24.0, y),
            Align2::LEFT_CENTER,
            label,
            font,
            text_color,
        );
        painter.text(
            pos2(rect.right() - 12.0, y),
            Align2::RIGHT_CENTER,
            count.to_string(),
            theme::body(12.5),
            if selected { INK_WASH } else { FADED },
        );
        theme::focus_ring(ui, &response, rect);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn empty_library(ui: &mut Ui) -> EmptyAction {
    let mut action = EmptyAction::None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.2).max(24.0));
        widgets::shelf_illustration(ui);
        ui.add_space(18.0);
        ui.label(
            RichText::new("Your library is empty")
                .font(theme::serif(26.0))
                .color(PAPER),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Add the books, films, TV shows and games you're reading, watching and playing.",
            )
            .color(INK_WASH),
        );
        ui.add_space(22.0);
        if theme::primary_button(ui, &format!("{}  Add your first item", icon::PLUS)).clicked() {
            action = EmptyAction::Add;
        }
        ui.add_space(18.0);
        ui.label(
            RichText::new("Or bring in what you've tracked elsewhere")
                .font(theme::body(12.5))
                .color(FADED),
        );
        ui.add_space(2.0);
        let sources = [
            (Source::Goodreads, "Goodreads"),
            (Source::Letterboxd, "Letterboxd"),
            (Source::Steam, "Steam"),
        ];
        let labels: Vec<String> = sources
            .iter()
            .map(|(source, name)| format!("{}  {name}", theme::kind_icon(source.kind())))
            .collect();
        // Centre the row by measuring it first.
        let padding = ui.spacing().button_padding.x * 2.0;
        let gap = ui.spacing().item_spacing.x;
        let width: f32 = labels
            .iter()
            .map(|label| {
                ui.painter()
                    .layout_no_wrap(label.clone(), theme::medium(13.5), GILT)
                    .size()
                    .x
                    + padding
            })
            .sum::<f32>()
            + gap * (labels.len() - 1) as f32;
        ui.horizontal(|ui| {
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            for ((source, _), label) in sources.iter().zip(&labels) {
                if ui
                    .add(theme::ghost_button(RichText::new(label).color(GILT)))
                    .clicked()
                {
                    action = EmptyAction::Import(*source);
                }
            }
        });
        ui.add_space(6.0);
        if ui
            .add(theme::ghost_button(
                RichText::new("Or try it with sample items").color(INK_WASH),
            ))
            .clicked()
        {
            action = EmptyAction::Samples;
        }
    });
    action
}

/// Returns true when "Clear filters" is clicked.
pub fn no_matches(ui: &mut Ui) -> bool {
    let mut clear = false;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.25).max(24.0));
        ui.label(
            RichText::new(icon::SEARCH)
                .font(theme::body(32.0))
                .color(FADED),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("Nothing matches")
                .font(theme::serif(24.0))
                .color(PAPER),
        );
        ui.label(RichText::new("Try a different search, or clear the filters.").color(INK_WASH));
        ui.add_space(14.0);
        clear = ui.button("Clear filters").clicked();
    });
    clear
}

/// "disk is full" becomes "Disk is full."
fn sentence(text: &str) -> String {
    let mut chars = text.trim_end_matches('.').chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).chain(['.']).collect()
}

/// The library couldn't be opened. `backup` is the newest copy of it, if there
/// is one. Returns true if you want to see the backups.
pub fn load_error(ui: &mut Ui, error: &str, path: &Path, backup: Option<&Path>) -> bool {
    let mut show_backups = false;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.22).max(24.0));
        ui.label(
            RichText::new(icon::WARNING)
                .font(theme::body(32.0))
                .color(theme::ROSE),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("Couldn't open your library")
                .font(theme::serif(24.0))
                .color(PAPER),
        );
        ui.add_space(6.0);
        ui.label(RichText::new(sentence(error)).color(theme::ROSE));
        ui.add_space(6.0);
        ui.label(
            RichText::new(path.display().to_string())
                .monospace()
                .color(FADED),
        );
        ui.add_space(12.0);
        ui.label(
            RichText::new(
                "Nothing has been changed. If the app is open twice, close both and try again.",
            )
            .color(INK_WASH),
        );
        if let Some(name) = backup.and_then(Path::file_name) {
            ui.label(
                RichText::new(format!(
                    "If that doesn't help, your last backup is {}. To go back to it, close \
                     the app and put a copy of it in the library's place.",
                    name.display()
                ))
                .color(INK_WASH),
            );
            ui.add_space(14.0);
            show_backups = ui.button("Show backups").clicked();
        }
    });
    show_backups
}

// ----- Backlog -----

/// A backlog row on the move.
struct DraggedPlan {
    kind: MediaKind,
    id: i64,
}

/// The backlog: what you plan to get to, a section for each kind, each in the
/// order you've set. `plans` are the planned items to show (after search), in
/// backlog order; `kinds` are the sections: all four, or the one you're viewing.
#[allow(clippy::too_many_arguments)]
pub fn backlog(
    ui: &mut Ui,
    items: &[Item],
    plans: &[usize],
    kinds: &[MediaKind],
    selected: Option<i64>,
    searching: bool,
    reveal: Option<usize>,
    mut art: Option<&mut CoverArt>,
) -> ViewAction {
    const GAP: f32 = 14.0;
    const MIN_WIDTH: f32 = 250.0;
    /// A single kind's backlog reads best as a column, not a full-width strip.
    const MAX_SINGLE_WIDTH: f32 = 760.0;

    let mut action = ViewAction::None;
    let reveal = reveal
        .and_then(|position| plans.get(position))
        .and_then(|&index| items[index].id);
    let available = ui.available_size();
    let fits = |count: usize| available.x + GAP >= count as f32 * (MIN_WIDTH + GAP);
    let per_row = match kinds.len() {
        0 | 1 => 1,
        count if fits(count) => count,
        _ if fits(2) => 2,
        _ => 1,
    };
    let rows = kinds.len().div_ceil(per_row).max(1);
    let detailed = kinds.len() == 1;
    let mut width = ((available.x - GAP * (per_row - 1) as f32) / per_row as f32).floor();
    let mut indent = 0.0;
    if detailed && width > MAX_SINGLE_WIDTH {
        indent = ((width - MAX_SINGLE_WIDTH) / 2.0).floor();
        width = MAX_SINGLE_WIDTH;
    }
    let shown_in = |kind: MediaKind| {
        plans
            .iter()
            .filter(|&&index| items[index].kind == kind)
            .count()
    };

    ScrollArea::vertical()
        .id_salt("backlog")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            for row in kinds.chunks(per_row) {
                // One row of sections fills the height, like columns on a board.
                // Wrapped rows fit their plans instead, and the view scrolls.
                let height = if rows == 1 {
                    available.y
                } else {
                    row.iter()
                        .map(|&kind| Section::natural_height(shown_in(kind), detailed, searching))
                        .fold(0.0, f32::max)
                };
                ui.horizontal_top(|ui| {
                    ui.add_space(indent);
                    for &kind in row {
                        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                        let shown: Vec<usize> = plans
                            .iter()
                            .copied()
                            .filter(|&index| items[index].kind == kind)
                            .collect();
                        let section = Section {
                            kind,
                            shown: &shown,
                            detailed,
                            searching,
                            selected,
                            reveal,
                        };
                        section.show(ui, rect, items, &mut art, &mut action);
                    }
                });
            }
        });
    action
}

/// One kind's backlog.
struct Section<'a> {
    kind: MediaKind,
    shown: &'a [usize],
    /// Just this kind is showing, so there's room for more about each plan.
    detailed: bool,
    searching: bool,
    selected: Option<i64>,
    reveal: Option<i64>,
}

impl Section<'_> {
    /// How tall a section is with `shown` plans and nothing cut off, up to
    /// a limit past which it scrolls.
    fn natural_height(shown: usize, detailed: bool, searching: bool) -> f32 {
        let header = 54.0;
        let labels = match (searching, shown) {
            (true, _) | (false, 0) => 0.0,
            (false, 1) => 20.0,
            (false, _) => 48.0,
        };
        let rows = shown as f32 * (PlanRow::height(detailed) + 2.0);
        let empty_hint = if shown == 0 { 40.0 } else { 0.0 };
        (header + labels + rows + empty_hint + 40.0).clamp(150.0, 560.0)
    }

    fn show(
        &self,
        ui: &mut Ui,
        rect: Rect,
        items: &[Item],
        art: &mut Option<&mut CoverArt>,
        action: &mut ViewAction,
    ) {
        ui.painter().rect(
            rect,
            CornerRadius::same(12),
            theme::BOARD,
            Stroke::new(1.0, theme::RULE_FAINT),
            StrokeKind::Inside,
        );
        let mut inner = ui.new_child(
            UiBuilder::new()
                .max_rect(rect.shrink(12.0))
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut inner;
        // The whole of this kind's backlog, whatever the search, for numbering and moving.
        let order: Vec<i64> = query::backlog_order(items, self.kind)
            .into_iter()
            .filter_map(|index| items[index].id)
            .collect();

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new(theme::kind_icon(self.kind))
                    .font(theme::body(18.0))
                    .color(GILT),
            );
            ui.label(
                RichText::new(self.kind.plural())
                    .font(theme::serif(18.0))
                    .color(PAPER),
            );
            ui.label(RichText::new(order.len().to_string()).color(FADED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let tooltip = format!("Plan {}", a_kind(self.kind));
                if theme::icon_button(ui, icon::PLUS, &tooltip).clicked() {
                    *action = ViewAction::New(self.kind);
                }
            });
        });
        ui.add_space(4.0);
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(
            line.x_range(),
            line.center().y,
            Stroke::new(1.0, theme::RULE_FAINT),
        );
        ui.add_space(6.0);

        if self.shown.is_empty() {
            ui.add_space(6.0);
            let hint = if self.searching {
                "No plans here match your search.".to_owned()
            } else {
                format!("{} line up here. Plan one with +.", wanted(self.kind))
            };
            ui.label(RichText::new(hint).color(INK_WASH));
            return;
        }

        ScrollArea::vertical()
            .id_salt(("backlog", self.kind.key()))
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (shown_position, &index) in self.shown.iter().enumerate() {
                    let item = &items[index];
                    let Some(id) = item.id else {
                        continue;
                    };
                    if !self.searching && shown_position < 2 {
                        let (label, color) = if shown_position == 0 {
                            ("Up next", GILT)
                        } else {
                            ui.add_space(8.0);
                            ("Later", FADED)
                        };
                        ui.label(RichText::new(label).font(theme::medium(12.0)).color(color));
                        ui.add_space(2.0);
                    }
                    let number = order
                        .iter()
                        .position(|&other| other == id)
                        .map_or(0, |p| p + 1);
                    let row = PlanRow {
                        item,
                        number,
                        selected: self.selected == Some(id),
                        detailed: self.detailed,
                        movable: !self.searching && order.len() > 1,
                    };
                    let (response, start) = row.show(ui, texture_for(art, item));
                    if start.clicked() {
                        *action = ViewAction::SetStatus(id, Status::InProgress);
                    } else if response.clicked() {
                        *action = ViewAction::Open(id);
                    }
                    self.drag_and_drop(ui, &response, item, &order, action);
                    item_menu(&response, item, action, Some(&order));
                    if self.reveal == Some(id) {
                        ui.scroll_to_rect(response.rect, None);
                    }
                }
                // Dropping below the last plan puts it at the end.
                let rest = ui.available_height().max(28.0);
                let (_, tail) =
                    ui.allocate_exact_size(vec2(ui.available_width(), rest), Sense::hover());
                if let Some(dragged) = tail.dnd_hover_payload::<DraggedPlan>()
                    && dragged.kind == self.kind
                {
                    let y = tail.rect.top() + 1.0;
                    ui.painter()
                        .hline(tail.rect.x_range(), y, Stroke::new(2.0, GILT));
                    if tail.dnd_release_payload::<DraggedPlan>().is_some() {
                        let reordered = query::moved(&order, dragged.id, order.len());
                        if reordered != order {
                            *action = ViewAction::Reorder(self.kind, reordered);
                        }
                    }
                }
            });
    }

    /// Picks a row up when you drag it, shows where it would land, and moves
    /// it there when you let go.
    fn drag_and_drop(
        &self,
        ui: &Ui,
        response: &Response,
        item: &Item,
        order: &[i64],
        action: &mut ViewAction,
    ) {
        let Some(id) = item.id else {
            return;
        };
        if response.drag_started() {
            response.dnd_set_drag_payload(DraggedPlan {
                kind: self.kind,
                id,
            });
        }
        if response.dragged()
            && let Some(pointer) = ui.ctx().pointer_interact_pos()
        {
            paint_drag_ghost(ui, response.id, pointer, &item.title);
        }
        let Some(dragged) = response.dnd_hover_payload::<DraggedPlan>() else {
            return;
        };
        if dragged.kind != self.kind || dragged.id == id {
            return;
        }
        let Some(pointer) = ui.ctx().pointer_interact_pos() else {
            return;
        };
        let below = pointer.y > response.rect.center().y;
        let y = if below {
            response.rect.bottom() + 1.0
        } else {
            response.rect.top() - 1.0
        };
        ui.painter()
            .hline(response.rect.x_range(), y, Stroke::new(2.0, GILT));
        if response.dnd_release_payload::<DraggedPlan>().is_some() {
            let here = order.iter().position(|&other| other == id).unwrap_or(0);
            let target = if below { here + 1 } else { here };
            let reordered = query::moved(order, dragged.id, target);
            if reordered != order {
                *action = ViewAction::Reorder(self.kind, reordered);
            }
        }
    }
}

/// The title on a card that follows the pointer while you drag a plan.
fn paint_drag_ghost(ui: &Ui, id: eframe::egui::Id, pointer: eframe::egui::Pos2, title: &str) {
    let painter = ui.ctx().layer_painter(eframe::egui::LayerId::new(
        eframe::egui::Order::Tooltip,
        id.with("ghost"),
    ));
    let galley = painter.layout_no_wrap(title.to_owned(), theme::semibold(14.0), PAPER);
    let rect = Rect::from_min_size(
        pointer + vec2(14.0, -18.0),
        vec2(galley.size().x + 46.0, 36.0),
    );
    painter.add(
        eframe::egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(150),
        }
        .as_shape(rect, CornerRadius::same(9)),
    );
    painter.rect(
        rect,
        CornerRadius::same(9),
        theme::RAISED_HOVER,
        Stroke::new(1.0, theme::faded(GILT, 0.7)),
        StrokeKind::Inside,
    );
    painter.text(
        pos2(rect.left() + 18.0, rect.center().y),
        Align2::CENTER_CENTER,
        icon::HANDLE,
        theme::body(15.0),
        GILT,
    );
    painter.galley(
        pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0),
        galley,
        PAPER,
    );
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
}

/// One plan in a backlog: its place in the queue, cover, title and byline,
/// with a Start button when you point at it.
struct PlanRow<'a> {
    item: &'a Item,
    number: usize,
    selected: bool,
    detailed: bool,
    movable: bool,
}

impl PlanRow<'_> {
    fn height(detailed: bool) -> f32 {
        if detailed { 84.0 } else { 64.0 }
    }

    /// Returns the row's response and the Start button's.
    fn show(&self, ui: &mut Ui, texture: Option<TextureHandle>) -> (Response, Response) {
        let height = Self::height(self.detailed);
        let sense = if self.movable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
        // The Start button sits over the row's right end and takes its own clicks.
        let start_rect = Rect::from_min_size(
            pos2(rect.right() - 78.0, rect.center().y - 14.0),
            vec2(70.0, 28.0),
        );
        let start = ui.interact(start_rect, row.id.with("start"), Sense::click());
        if !ui.is_rect_visible(rect) {
            return (row, start);
        }

        let pointing = row.hovered() || start.hovered() || row.dragged();
        let painter = ui.painter();
        if self.selected {
            painter.rect_filled(
                rect,
                CornerRadius::same(8),
                theme::mix(theme::BOARD, GILT, 0.08),
            );
            let mark =
                Rect::from_min_size(rect.min + vec2(0.0, 10.0), vec2(3.0, rect.height() - 20.0));
            painter.rect_filled(mark, CornerRadius::same(1), GILT);
        } else if pointing {
            painter.rect_filled(rect, CornerRadius::same(8), theme::RAISED);
        }

        let center_y = rect.center().y;
        let mut x = rect.left() + 8.0;
        if self.movable && pointing {
            painter.text(
                pos2(x + 5.0, center_y),
                Align2::CENTER_CENTER,
                icon::HANDLE,
                theme::body(15.0),
                FADED,
            );
        }
        x += 12.0;
        let number_color = if self.number == 1 { GILT } else { FADED };
        painter.text(
            pos2(x + 11.0, center_y),
            Align2::CENTER_CENTER,
            self.number.to_string(),
            theme::serif(15.0),
            number_color,
        );
        x += 28.0;

        let cover_height = height - 14.0;
        let cover = Rect::from_min_size(
            pos2(x, center_y - cover_height / 2.0),
            vec2((cover_height * 2.0 / 3.0).round(), cover_height),
        );
        theme::cover_shadow(painter, cover, 3);
        widgets::paint_cover(ui, cover, Binding::from(self.item), texture.as_ref(), 3);

        let show_start = pointing || self.selected;
        let text_left = cover.right() + 12.0;
        let text_right = if show_start {
            start_rect.left() - 8.0
        } else {
            rect.right() - 10.0
        };
        let width = (text_right - text_left).max(24.0);
        let mut lines = vec![(self.item.title.clone(), theme::semibold(14.0), PAPER)];
        let byline = creator_and_year(self.item);
        if !byline.is_empty() {
            lines.push((byline, theme::body(12.5), INK_WASH));
        }
        if self.detailed
            && let Some(extra) = plan_details(self.item)
        {
            lines.push((extra, theme::body(12.5), FADED));
        }
        let painter = ui.painter();
        let galleys: Vec<_> = lines
            .into_iter()
            .map(|(text, font, color)| {
                let mut job = LayoutJob::simple_singleline(text, font, color);
                job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(width);
                painter.layout_job(job)
            })
            .collect();
        let gap = 3.0;
        let total: f32 = galleys.iter().map(|galley| galley.size().y).sum::<f32>()
            + gap * (galleys.len().saturating_sub(1)) as f32;
        let mut y = center_y - total / 2.0;
        for galley in galleys {
            let line_height = galley.size().y;
            painter.galley(pos2(text_left, y), galley, PAPER);
            y += line_height + gap;
        }

        if show_start {
            let fill = if start.hovered() {
                theme::RAISED_HOVER
            } else {
                theme::faded(theme::RAISED_HOVER, 0.7)
            };
            painter.rect_filled(start_rect, CornerRadius::same(7), fill);
            let mut job = LayoutJob::default();
            job.append(icon::PLAY, 0.0, TextFormat::simple(theme::body(13.0), GILT));
            job.append("Start", 6.0, TextFormat::simple(theme::medium(13.0), PAPER));
            let galley = painter.layout_job(job);
            painter.galley(start_rect.center() - galley.size() / 2.0, galley, PAPER);
        }
        theme::focus_ring(ui, &row, rect);

        let on_handle = row
            .hover_pos()
            .is_some_and(|pos| pos.x < rect.left() + 22.0);
        let cursor = if self.movable && on_handle {
            CursorIcon::Grab
        } else {
            CursorIcon::PointingHand
        };
        (
            row.on_hover_cursor(cursor),
            start
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Move it to In progress"),
        )
    }
}

/// Format or platform, then tags or the start of the notes, for the roomier
/// single-kind backlog.
fn plan_details(item: &Item) -> Option<String> {
    let note = item.notes.lines().next().unwrap_or_default();
    let parts: Vec<&str> = [item.platform.as_str(), item.tags.as_str(), note]
        .into_iter()
        .filter(|part| !part.is_empty())
        .take(2)
        .collect();
    (!parts.is_empty()).then(|| parts.join("   "))
}

/// "Books you want to read", for an empty backlog.
fn wanted(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Book => "Books you want to read",
        MediaKind::Film => "Films you want to watch",
        MediaKind::Show => "Shows you want to watch",
        MediaKind::Game => "Games you want to play",
    }
}

/// "a book", "a TV show".
fn a_kind(kind: MediaKind) -> String {
    match kind {
        MediaKind::Show => "a TV show".to_owned(),
        kind => format!("a {}", kind.label().to_lowercase()),
    }
}
