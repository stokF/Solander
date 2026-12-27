//! The add/edit panel and the checks that run when you save.

use std::str::FromStr;

use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, CursorIcon, Frame, Key, Label, Layout, Margin,
    Rect, RichText, ScrollArea, Sense, Spinner, Stroke, StrokeKind, TextEdit, TextureHandle, Ui,
    text::LayoutJob, vec2,
};
use egui_extras::DatePickerButton;
use jiff::civil::Date;

use crate::{
    links,
    model::{Item, MediaKind, Status, format_rating},
    platform,
    theme::{self, FADED, GILT, INK_WASH, PAPER, Segment, TEXT as TEXT_SOFT, icon},
    widgets::{self, Binding},
};

/// The editable form of an item. Numbers stay as text until you save,
/// so half-typed input doesn't fight you.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub kind: MediaKind,
    pub title: String,
    pub creator: String,
    pub year: String,
    pub status: Status,
    pub rating: Option<u8>,
    pub progress: String,
    pub total: String,
    pub platform: String,
    pub tags: String,
    pub started_on: Option<Date>,
    pub finished_on: Option<Date>,
    /// Earlier finishes, oldest first.
    pub previous_finishes: Vec<Date>,
    pub notes: String,
}

impl Draft {
    pub fn from_item(item: &Item) -> Self {
        let text = |value: Option<u32>| value.map(|n| n.to_string()).unwrap_or_default();
        Self {
            kind: item.kind,
            title: item.title.clone(),
            creator: item.creator.clone(),
            year: item.year.map(|y| y.to_string()).unwrap_or_default(),
            status: item.status,
            rating: item.rating,
            progress: text(item.progress),
            total: text(item.progress_total),
            platform: item.platform.clone(),
            tags: item.tags.clone(),
            started_on: item.started_on,
            finished_on: item.finished_on,
            previous_finishes: item.previous_finishes.clone(),
            notes: item.notes.clone(),
        }
    }

    /// Changes the status, filling in the obvious dates: starting something
    /// sets the start date, finishing it sets the finish date and completes the progress.
    pub fn set_status(&mut self, status: Status, today: Date) {
        self.status = status;
        match status {
            Status::InProgress => {
                self.started_on.get_or_insert(today);
            }
            Status::Finished => {
                self.finished_on.get_or_insert(today);
                if self.kind.progress_has_total() && !self.total.trim().is_empty() {
                    self.progress = self.total.trim().to_owned();
                }
            }
            Status::Planned | Status::OnHold | Status::Dropped => {}
        }
    }

    /// Finishing it again today: the last finish joins the earlier ones.
    pub fn finish_again(&mut self, today: Date) {
        if let Some(last) = self.finished_on
            && last != today
        {
            self.previous_finishes.push(last);
            crate::model::tidy_finishes(&mut self.previous_finishes, Some(today));
        }
        self.finished_on = Some(today);
        self.set_status(Status::Finished, today);
    }

    /// Checks the form and builds the item to save, or explains what's wrong.
    pub fn apply(&self, base: &Item) -> Result<Item, String> {
        let title = self.title.trim();
        if title.is_empty() {
            return Err("Give it a title.".to_owned());
        }
        let year: Option<i32> = parse_number(&self.year)
            .map_err(|_| "Year should be a number, like 2024.".to_owned())?;
        if year.is_some_and(|year| !(1..=9999).contains(&year)) {
            return Err("Year should be between 1 and 9999.".to_owned());
        }

        let (progress, total) = match self.kind.progress_unit() {
            None => (None, None),
            Some(unit) => {
                let progress: Option<u32> = parse_number(&self.progress)
                    .map_err(|_| format!("Progress should be a whole number of {unit}."))?;
                let total: Option<u32> = if self.kind.progress_has_total() {
                    parse_number(&self.total)
                        .map_err(|_| format!("The total should be a whole number of {unit}."))?
                } else {
                    None
                };
                if let (Some(done), Some(total)) = (progress, total)
                    && done > total
                {
                    return Err(format!(
                        "Progress ({done}) is more than the total ({total})."
                    ));
                }
                (progress, total)
            }
        };

        if let (Some(started), Some(finished)) = (self.started_on, self.finished_on)
            && finished < started
        {
            return Err("The finish date is before the start date.".to_owned());
        }

        let mut item = base.clone();
        item.kind = self.kind;
        item.title = title.to_owned();
        item.creator = self.creator.trim().to_owned();
        item.year = year;
        item.status = self.status;
        item.rating = self.rating;
        item.progress = progress;
        item.progress_total = total;
        item.platform = self.platform.trim().to_owned();
        item.tags = normalise_tags(&self.tags);
        item.started_on = self.started_on;
        item.finished_on = self.finished_on;
        item.previous_finishes = self.previous_finishes.clone();
        crate::model::tidy_finishes(&mut item.previous_finishes, item.finished_on);
        item.notes = self.notes.trim_end().to_owned();
        Ok(item)
    }
}

/// Empty means "not set". Spaces and thousands separators are ignored.
fn parse_number<T: FromStr>(text: &str) -> Result<Option<T>, T::Err> {
    let cleaned: String = text
        .chars()
        .filter(|c| !matches!(c, ',' | ' ' | '_'))
        .collect();
    if cleaned.is_empty() {
        Ok(None)
    } else {
        cleaned.parse().map(Some)
    }
}

fn normalise_tags(text: &str) -> String {
    text.split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

pub enum EditorAction {
    None,
    Save,
    Close,
    Delete,
    FindCover,
    ChooseCover,
    PickCover(usize),
    ClosePicker,
    UseLink(String),
    RemoveCover,
}

/// More about the item, worked out by the app each frame.
#[derive(Default)]
pub struct Extras {
    /// From the episode guide: what's up next, or when it airs.
    pub episodes: Option<String>,
    /// The item's pages elsewhere: ("Goodreads", address).
    pub pages: Vec<(&'static str, String)>,
}

/// What the editor shows about the item's cover, worked out by the app each frame.
#[derive(Default)]
pub struct CoverView {
    pub texture: Option<TextureHandle>,
    /// The colour of light the cover casts, once its art has loaded.
    pub light: Option<Color32>,
    /// "TVmaze", "Your image" and so on.
    pub source: Option<String>,
    pub busy: bool,
    /// Covers need a saved item.
    pub saved: bool,
    /// Removed on purpose, so automatic lookups leave it alone.
    pub removed: bool,
    /// Whether covers are looked up automatically.
    pub automatic: bool,
    /// "Stay offline" is on, so covers can only come from a file.
    pub offline: bool,
    pub picker: PickerView,
}

#[derive(Default)]
pub enum PickerView {
    #[default]
    Closed,
    Loading,
    /// (label, source, preview) for each possible cover.
    Ready(Vec<(String, &'static str, TextureHandle)>),
}

pub struct Editor {
    /// The item as it was when the editor opened (or a blank one).
    base: Item,
    initial: Draft,
    pub draft: Draft,
    pub error: Option<String>,
    focus_title: bool,
    /// The "Image link" box.
    link: String,
    show_link: bool,
}

impl Editor {
    pub fn new_item(kind: MediaKind) -> Self {
        let base = Item::new(kind, "");
        let draft = Draft::from_item(&base);
        Self {
            base,
            initial: draft.clone(),
            draft,
            error: None,
            focus_title: true,
            link: String::new(),
            show_link: false,
        }
    }

    pub fn edit(item: &Item) -> Self {
        let draft = Draft::from_item(item);
        Self {
            base: item.clone(),
            initial: draft.clone(),
            draft,
            error: None,
            focus_title: false,
            link: String::new(),
            show_link: false,
        }
    }

    pub fn clear_link(&mut self) {
        self.link.clear();
        self.show_link = false;
    }

    pub fn item_id(&self) -> Option<i64> {
        self.base.id
    }

    pub fn is_new(&self) -> bool {
        self.base.id.is_none()
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.initial
    }

    pub fn build(&self) -> Result<Item, String> {
        self.draft.apply(&self.base)
    }

    /// Takes details filled in from elsewhere (a cover match, an episode
    /// guide) wherever the item was blank and you haven't typed anything.
    pub fn fill_blanks(&mut self, item: &Item) {
        let fresh = Draft::from_item(item);
        if self.initial.creator.trim().is_empty() && self.draft.creator == self.initial.creator {
            self.draft.creator.clone_from(&fresh.creator);
            self.initial.creator = fresh.creator;
            self.base.creator.clone_from(&item.creator);
        }
        if self.initial.year.is_empty() && self.draft.year == self.initial.year {
            self.draft.year.clone_from(&fresh.year);
            self.initial.year = fresh.year;
            self.base.year = item.year;
        }
        // An episode count can also be kept up to date, if you haven't changed it here.
        if self.draft.total == self.initial.total {
            self.draft.total.clone_from(&fresh.total);
            self.initial.total = fresh.total;
            self.base.progress_total = item.progress_total;
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        today: Date,
        cover: &CoverView,
        extras: &Extras,
    ) -> EditorAction {
        let mut action = EditorAction::None;

        // The cover lights the top of the panel in its own colour, easing from
        // one item's colour to the next.
        let light = cover
            .light
            .unwrap_or_else(|| theme::as_light(theme::cloth_color(self.draft.title.trim())));
        let glow_id = egui::Id::unique("editor_cover_light");
        let ctx = ui.ctx().clone();
        let ease = |channel: usize, value: u8| {
            ctx.animate_value_with_time(glow_id.with(channel), value as f32, 0.4)
                .round() as u8
        };
        let light = Color32::from_rgb(ease(0, light.r()), ease(1, light.g()), ease(2, light.b()));
        let panel = ui.clip_rect();
        theme::paint_glow(
            ui.painter(),
            Rect::from_min_size(panel.min, vec2(panel.width(), 400.0)),
            light,
            0.26,
        );

        egui::Panel::top("editor_header")
            .frame(Frame::new().inner_margin(Margin::symmetric(0, 6)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let note = if self.is_new() {
                        new_item_note(self.draft.kind)
                    } else {
                        let added =
                            widgets::format_date(platform::local_date(self.base.created_at));
                        let updated = widgets::relative_date(
                            platform::local_date(self.base.updated_at),
                            today,
                        );
                        let updated = match updated.as_str() {
                            "Today" | "Yesterday" => updated.to_lowercase(),
                            _ => updated,
                        };
                        format!("Added {added}, updated {updated}")
                    };
                    ui.label(RichText::new(note).font(theme::body(12.5)).color(FADED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_button(ui, icon::CLOSE, "Close (Esc)").clicked() {
                            action = EditorAction::Close;
                        }
                    });
                });
            });

        egui::Panel::bottom("editor_footer")
            .frame(Frame::new().inner_margin(Margin {
                left: 0,
                right: 0,
                top: 12,
                bottom: 6,
            }))
            .show(ui, |ui| {
                if let Some(error) = &self.error {
                    ui.label(
                        RichText::new(format!("{}  {error}", icon::WARNING)).color(theme::ROSE),
                    );
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Save")
                        .on_hover_text("Ctrl+S")
                        .clicked()
                    {
                        action = EditorAction::Save;
                    }
                    if ui.button("Cancel").clicked() {
                        action = EditorAction::Close;
                    }
                    if !self.is_new() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let delete = theme::ghost_button(
                                RichText::new(format!("{}  Delete", icon::TRASH))
                                    .color(theme::ROSE),
                            );
                            if ui.add(delete).on_hover_text("Delete this item").clicked() {
                                action = EditorAction::Delete;
                            }
                        });
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(Frame::new())
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.form(ui, today, cover, extras, &mut action));
            });

        action
    }

    fn form(
        &mut self,
        ui: &mut Ui,
        today: Date,
        cover: &CoverView,
        extras: &Extras,
        action: &mut EditorAction,
    ) {
        ui.add_space(6.0);
        self.showcase(ui, cover);
        ui.add_space(12.0);
        self.cover_controls(ui, cover, action);
        ui.add_space(18.0);
        {
            let draft = &mut self.draft;
            let kinds: Vec<Segment<'_, MediaKind>> = MediaKind::ALL
                .into_iter()
                .map(|kind| Segment::new(kind, kind.label()).icon(theme::kind_icon(kind)))
                .collect();
            theme::segmented(ui, &mut draft.kind, &kinds);
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for status in Status::ALL {
                    let selected = draft.status == status;
                    if widgets::status_option(ui, status, selected).clicked() && !selected {
                        draft.set_status(status, today);
                    }
                }
            });
        }
        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);
        let draft = &mut self.draft;

        egui::Grid::new("editor_fields")
            .num_columns(2)
            .spacing([14.0, 10.0])
            .min_col_width(66.0)
            .show(ui, |ui| {
                field_label(ui, "Title");
                let title = ui.add(wide(&mut draft.title).hint_text("Required"));
                if std::mem::take(&mut self.focus_title) {
                    title.request_focus();
                }
                ui.end_row();

                field_label(ui, draft.kind.creator_label());
                ui.add(wide(&mut draft.creator));
                ui.end_row();

                field_label(ui, "Year");
                ui.add(narrow(&mut draft.year, 76.0).hint_text("e.g. 2024"));
                ui.end_row();

                field_label(ui, "Rating");
                ui.horizontal(|ui| {
                    widgets::rating_picker(ui, &mut draft.rating, 20.0);
                    ui.add_space(4.0);
                    match draft.rating {
                        Some(rating) => {
                            ui.label(
                                RichText::new(format!("{} / 5", format_rating(rating)))
                                    .color(INK_WASH),
                            );
                            let clear = theme::ghost_button(
                                RichText::new("Clear")
                                    .font(theme::medium(12.5))
                                    .color(INK_WASH),
                            );
                            if ui.add(clear).clicked() {
                                draft.rating = None;
                            }
                        }
                        None => {
                            ui.label(RichText::new("Not rated").color(FADED));
                        }
                    }
                });
                ui.end_row();

                if let Some(unit) = draft.kind.progress_unit() {
                    field_label(ui, "Progress");
                    ui.horizontal(|ui| {
                        ui.add(narrow(&mut draft.progress, 60.0));
                        if draft.kind.progress_has_total() {
                            ui.label(RichText::new("of").color(INK_WASH));
                            ui.add(narrow(&mut draft.total, 60.0));
                        }
                        ui.label(RichText::new(unit).color(INK_WASH));
                        step_buttons(ui, draft);
                    });
                    ui.end_row();
                    if let Some(note) = &extras.episodes {
                        ui.label("");
                        ui.add(
                            Label::new(
                                RichText::new(format!("{}  {note}", icon::SHOW))
                                    .font(theme::body(12.5))
                                    .color(INK_WASH),
                            )
                            .wrap(),
                        );
                        ui.end_row();
                    }
                }

                field_label(ui, draft.kind.platform_label());
                ui.add(wide(&mut draft.platform).hint_text(draft.kind.platform_hint()));
                ui.end_row();

                field_label(ui, "Tags");
                ui.add(wide(&mut draft.tags).hint_text("sci-fi, favourites"));
                ui.end_row();

                field_label(ui, "Started");
                date_field(ui, &mut draft.started_on, "started_on", today);
                ui.end_row();

                field_label(ui, "Finished");
                ui.horizontal(|ui| {
                    date_field(ui, &mut draft.finished_on, "finished_on", today);
                    if draft.status == Status::Finished && draft.finished_on.is_some() {
                        let again = theme::ghost_button(
                            RichText::new(format!(
                                "{}  {}",
                                icon::REFRESH,
                                draft.kind.again_label()
                            ))
                            .font(theme::medium(12.5))
                            .color(GILT),
                        );
                        if ui
                            .add(again)
                            .on_hover_text("Logs finishing it again today, and keeps this date")
                            .clicked()
                        {
                            draft.finish_again(today);
                        }
                    }
                });
                ui.end_row();

                if !draft.previous_finishes.is_empty() {
                    field_label(ui, "Before");
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        let mut remove = None;
                        for (index, day) in draft.previous_finishes.iter().enumerate().rev() {
                            let chip = Button::new(
                                RichText::new(format!(
                                    "{}  {}",
                                    widgets::format_date(*day),
                                    icon::CLOSE
                                ))
                                .font(theme::body(12.5))
                                .color(TEXT_SOFT),
                            )
                            .corner_radius(CornerRadius::same(12));
                            if ui.add(chip).on_hover_text("Remove this date").clicked() {
                                remove = Some(index);
                            }
                        }
                        if let Some(index) = remove {
                            draft.previous_finishes.remove(index);
                        }
                    });
                    ui.end_row();
                }

                if !extras.pages.is_empty() {
                    field_label(ui, "Also on");
                    ui.horizontal_wrapped(|ui| {
                        for (site, page) in &extras.pages {
                            let open = theme::ghost_button(
                                RichText::new(format!("{site}  {}", icon::OPEN_EXTERNAL))
                                    .font(theme::medium(12.5))
                                    .color(GILT),
                            );
                            if ui.add(open).on_hover_text(page).clicked() {
                                links::open(ui.ctx(), page);
                            }
                        }
                    });
                    ui.end_row();
                }
            });

        ui.add_space(14.0);
        field_label(ui, "Notes");
        ui.add_space(2.0);
        ui.add(
            TextEdit::multiline(&mut draft.notes)
                .hint_text("Thoughts, quotes, where you left off...")
                .desired_rows(6)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 8)),
        );
        ui.add_space(10.0);
    }

    /// The cover large, beside the title: the top of the panel. It follows
    /// your edits as you type.
    fn showcase(&self, ui: &mut Ui, cover: &CoverView) {
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(112.0, 168.0), Sense::hover());
            theme::cover_shadow(ui.painter(), rect, 5);
            let binding = Binding {
                title: self.draft.title.trim(),
                creator: self.draft.creator.trim(),
                kind: self.draft.kind,
            };
            widgets::paint_cover(ui, rect, binding, cover.texture.as_ref(), 5);
            if cover.busy {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(5),
                    Color32::from_black_alpha(120),
                );
                // Painted over the cover, without taking up room in the layout.
                Spinner::new()
                    .color(PAPER)
                    .paint_at(ui, Rect::from_center_size(rect.center(), vec2(26.0, 26.0)));
            }
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.add_space(2.0);
                let title = self.draft.title.trim();
                let (text, color) = if title.is_empty() {
                    ("Untitled", FADED)
                } else {
                    (title, PAPER)
                };
                let mut job = LayoutJob::simple(
                    text.to_owned(),
                    theme::serif(24.0),
                    color,
                    ui.available_width(),
                );
                job.wrap.max_rows = 3;
                ui.label(job);
                let byline = byline(self.draft.creator.trim(), self.draft.year.trim());
                if !byline.is_empty() {
                    ui.label(
                        RichText::new(byline)
                            .font(theme::body(14.5))
                            .color(INK_WASH),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    widgets::status_chip(ui, self.draft.status);
                    if self.draft.rating.is_some() {
                        widgets::rating_stars(ui, self.draft.rating, 13.0);
                    }
                });
            });
        });
    }

    /// Where the cover came from and the ways to change it, plus the link box
    /// and the picker when they're open.
    fn cover_controls(&mut self, ui: &mut Ui, cover: &CoverView, action: &mut EditorAction) {
        let status = if cover.busy {
            "Looking for a cover...".to_owned()
        } else if !cover.saved {
            if cover.automatic {
                "A cover is looked up when you save.".to_owned()
            } else {
                "Save first, then add a cover.".to_owned()
            }
        } else if let Some(source) = &cover.source {
            match source.as_str() {
                "Your image" => "Your own picture".to_owned(),
                "Image link" => "Cover from an image link".to_owned(),
                source => format!("Cover from {source}"),
            }
        } else if cover.removed {
            "No cover".to_owned()
        } else if cover.offline {
            "No cover yet, as you're staying offline".to_owned()
        } else {
            "No cover found yet".to_owned()
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(status)
                    .font(theme::body(13.0))
                    .color(INK_WASH),
            );
            if cover.saved && cover.texture.is_some() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let remove = theme::ghost_button(
                        RichText::new("Remove")
                            .font(theme::medium(12.5))
                            .color(INK_WASH),
                    );
                    if ui
                        .add(remove)
                        .on_hover_text("Go back to the cloth cover")
                        .clicked()
                    {
                        *action = EditorAction::RemoveCover;
                    }
                });
            }
        });
        if !cover.saved {
            return;
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let mut button = |glyph: &str, label: &str, about: &str| {
                let text = RichText::new(format!("{glyph}  {label}")).font(theme::medium(13.0));
                ui.add_enabled(!cover.offline, Button::new(text))
                    .on_hover_text(about)
                    .on_disabled_hover_text("Turn off “Stay offline” in the menu to use this")
                    .clicked()
            };
            if button(icon::REFRESH, "Find again", "Look the cover up again") {
                *action = EditorAction::FindCover;
            }
            if button(icon::IMAGES, "Choose...", "Pick from other matches") {
                *action = EditorAction::ChooseCover;
            }
            if button(
                icon::LINK,
                "Image link...",
                "Use an image from a web address",
            ) {
                self.show_link = !self.show_link;
            }
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new("Or drop an image file onto the window.")
                .font(theme::body(12.5))
                .color(FADED),
        );

        if self.show_link && !cover.offline {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 64.0).max(80.0);
                let field = ui.add(
                    TextEdit::singleline(&mut self.link)
                        .hint_text("https://example.com/cover.jpg")
                        .desired_width(width)
                        .margin(Margin::symmetric(10, 6)),
                );
                let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                if (ui.button("Use").clicked() || entered) && !self.link.trim().is_empty() {
                    *action = EditorAction::UseLink(self.link.trim().to_owned());
                }
            });
        }

        match &cover.picker {
            PickerView::Closed => {}
            PickerView::Loading => {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add(Spinner::new().size(16.0));
                    ui.label(RichText::new("Finding possible covers...").color(INK_WASH));
                });
            }
            PickerView::Ready(choices) => {
                ui.add_space(10.0);
                Frame::new()
                    .fill(theme::WELL)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Pick a cover")
                                    .font(theme::semibold(14.0))
                                    .color(PAPER),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::icon_button(ui, icon::CLOSE, "Close").clicked() {
                                    *action = EditorAction::ClosePicker;
                                }
                            });
                        });
                        if choices.is_empty() {
                            ui.label(
                                RichText::new("Nothing found. Try an image link instead.")
                                    .color(INK_WASH),
                            );
                        }
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
                            for (index, (label, source, texture)) in choices.iter().enumerate() {
                                let (rect, response) =
                                    ui.allocate_exact_size(vec2(64.0, 96.0), Sense::click());
                                theme::cover_shadow(ui.painter(), rect, 4);
                                widgets::paint_image(ui, rect, texture, 4);
                                if response.hovered() || response.has_focus() {
                                    ui.painter().rect_stroke(
                                        rect.expand(3.0),
                                        CornerRadius::same(7),
                                        Stroke::new(2.0, GILT),
                                        StrokeKind::Outside,
                                    );
                                }
                                let clicked = response
                                    .on_hover_text(format!("{label}\nfrom {source}"))
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked();
                                if clicked {
                                    *action = EditorAction::PickCover(index);
                                }
                            }
                        });
                    });
            }
        }
    }
}

/// "New book", "New TV show".
fn new_item_note(kind: MediaKind) -> String {
    match kind {
        MediaKind::Show => "New TV show".to_owned(),
        kind => format!("New {}", kind.label().to_lowercase()),
    }
}

/// "Frank Herbert, 1965", from what's typed so far.
fn byline(creator: &str, year: &str) -> String {
    match (creator.is_empty(), year.is_empty()) {
        (false, false) => format!("{creator}, {year}"),
        (false, true) => creator.to_owned(),
        (true, false) => year.to_owned(),
        (true, true) => String::new(),
    }
}

/// One less and one more, for logging progress without typing.
fn step_buttons(ui: &mut Ui, draft: &mut Draft) {
    let current: u32 = draft.progress.trim().parse().unwrap_or(0);
    let total: Option<u32> = draft.total.trim().parse().ok();
    ui.spacing_mut().item_spacing.x = 2.0;
    if theme::icon_button(ui, icon::MINUS, "One less").clicked() {
        draft.progress = current.saturating_sub(1).to_string();
    }
    if theme::icon_button(ui, icon::PLUS, "One more").clicked() {
        let next = current.saturating_add(1);
        draft.progress = total.map_or(next, |total| next.min(total)).to_string();
    }
}

fn field_label(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::medium(13.0))
            .color(INK_WASH),
    );
}

/// A single-line text box that fills the column.
fn wide(text: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(text)
        .desired_width(f32::INFINITY)
        .margin(Margin::symmetric(10, 6))
}

/// A short single-line text box, for numbers.
fn narrow(text: &mut String, width: f32) -> TextEdit<'_> {
    TextEdit::singleline(text)
        .desired_width(width)
        .margin(Margin::symmetric(10, 6))
}

fn date_field(ui: &mut Ui, value: &mut Option<Date>, id: &str, today: Date) {
    ui.horizontal(|ui| {
        let mut clear = false;
        if let Some(date) = value.as_mut() {
            ui.add(
                DatePickerButton::new(date)
                    .id_salt(id)
                    .format("%-d %b %Y")
                    .calendar_week(false)
                    .show_icon(false),
            );
            clear = theme::icon_button(ui, icon::CLOSE, "Clear date").clicked();
        } else if ui.button(format!("{}  Set date", icon::CALENDAR)).clicked() {
            *value = Some(today);
        }
        if clear {
            *value = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn draft(kind: MediaKind) -> (Item, Draft) {
        let base = Item::new(kind, "");
        let mut draft = Draft::from_item(&base);
        draft.title = "  Something  ".into();
        (base, draft)
    }

    #[test]
    fn title_is_required_and_trimmed() {
        let (base, mut draft) = draft(MediaKind::Book);
        assert_eq!(draft.apply(&base).unwrap().title, "Something");
        draft.title = "   ".into();
        assert!(draft.apply(&base).is_err());
    }

    #[test]
    fn numbers_are_checked() {
        let (base, mut draft) = draft(MediaKind::Book);
        draft.year = "twenty".into();
        assert!(draft.apply(&base).unwrap_err().contains("Year"));
        draft.year = "1,965".into();
        draft.progress = "1,200".into();
        draft.total = "".into();
        let item = draft.apply(&base).unwrap();
        assert_eq!(item.year, Some(1965));
        assert_eq!(item.progress, Some(1200));

        draft.total = "300".into();
        assert!(
            draft
                .apply(&base)
                .unwrap_err()
                .contains("more than the total")
        );
        draft.progress = "-3".into();
        assert!(draft.apply(&base).unwrap_err().contains("whole number"));
    }

    #[test]
    fn films_drop_progress_and_games_drop_totals() {
        let (base, mut draft) = draft(MediaKind::Film);
        draft.progress = "5".into();
        draft.total = "10".into();
        let film = draft.apply(&base).unwrap();
        assert_eq!((film.progress, film.progress_total), (None, None));

        draft.kind = MediaKind::Game;
        let game = draft.apply(&base).unwrap();
        assert_eq!((game.progress, game.progress_total), (Some(5), None));
    }

    #[test]
    fn finish_date_cannot_come_before_start() {
        let (base, mut draft) = draft(MediaKind::Show);
        draft.started_on = Some(date(2026, 12, 10));
        draft.finished_on = Some(date(2026, 12, 1));
        assert!(draft.apply(&base).is_err());
        draft.finished_on = Some(date(2026, 12, 10));
        assert!(draft.apply(&base).is_ok());
    }

    #[test]
    fn status_changes_fill_in_dates_and_progress() {
        let today = date(2026, 12, 20);
        let (_, mut draft) = draft(MediaKind::Book);
        draft.total = "300".into();

        draft.set_status(Status::InProgress, today);
        assert_eq!(draft.started_on, Some(today));

        draft.started_on = Some(date(2026, 12, 1));
        draft.set_status(Status::Finished, today);
        assert_eq!(draft.started_on, Some(date(2026, 12, 1)));
        assert_eq!(draft.finished_on, Some(today));
        assert_eq!(draft.progress, "300");
    }

    #[test]
    fn tags_are_tidied() {
        let (base, mut draft) = draft(MediaKind::Game);
        draft.tags = " rpg ,, co-op,".into();
        assert_eq!(draft.apply(&base).unwrap().tags, "rpg, co-op");
    }

    #[test]
    fn editor_tracks_unsaved_changes() {
        let mut editor = Editor::new_item(MediaKind::Book);
        assert!(!editor.is_dirty());
        editor.draft.title.push('x');
        assert!(editor.is_dirty());
    }
}
