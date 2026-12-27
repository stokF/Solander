//! The import dialog: where to get each export, connecting Steam, and what an
//! import is about to change before it changes anything.

use std::{collections::HashMap, path::PathBuf, time::SystemTime};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Label, Layout, Margin, RichText, ScrollArea,
    Sense, Spinner, TextEdit, Ui, vec2,
};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};

use crate::{
    APP_NAME,
    import::{
        Batch, Group, Source,
        files::Download,
        goodreads, letterboxd,
        merge::{Change, Plan, Step},
        steam,
    },
    links,
    model::Status,
    secrets,
    theme::{self, FADED, GILT, INK_WASH, PAPER, TEXT, icon},
    widgets,
};

const WIDTH: f32 = 500.0;

/// Which Steam games to add, beyond keeping the ones you track up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamChoices {
    pub recent: bool,
    pub played: bool,
    pub never_played: bool,
}

impl Default for SteamChoices {
    fn default() -> Self {
        Self {
            recent: true,
            played: false,
            never_played: false,
        }
    }
}

impl SteamChoices {
    pub fn includes(self, group: Group) -> bool {
        match group {
            Group::Everything => true,
            Group::Recent => self.recent,
            Group::Played => self.played,
            Group::NeverPlayed => self.never_played,
        }
    }
}

pub enum Dialog {
    /// Where to get an export, and any already downloaded.
    Files(FilesStep),
    /// Connecting Steam, or syncing once it's connected.
    Steam(SteamStep),
    /// What an import will do.
    Preview(Preview),
}

pub struct FilesStep {
    pub source: Source,
    pub found: Vec<Download>,
    /// When the Downloads folder was last looked at, in seconds of app time.
    pub looked_at: f64,
    pub error: Option<String>,
}

pub struct SteamStep {
    /// A newly typed key. Empty when using the saved one.
    pub key: String,
    pub saved_key: bool,
    pub profile: String,
    pub busy: bool,
    pub error: Option<String>,
}

pub struct Preview {
    pub batch: Batch,
    pub plan: Plan,
    pub choices: SteamChoices,
    /// For Steam: how many games in each group aren't in the library yet.
    pub new_in_group: HashMap<Group, usize>,
    pub sync_on_start: bool,
}

#[derive(Debug, PartialEq)]
pub enum DialogAction {
    None,
    Close,
    /// Read this export.
    Open(PathBuf),
    /// Time to look in the Downloads folder again.
    LookAgain,
    /// Read the Steam library with the form's key and profile.
    Connect,
    ForgetKey,
    /// The Steam choices changed, so the plan needs working out again.
    Replan,
    Apply,
}

pub fn show(ctx: &egui::Context, dialog: &mut Dialog, now: f64, today: Date) -> DialogAction {
    let mut action = DialogAction::None;
    let frame = Frame::window(&ctx.global_style()).inner_margin(Margin::same(24));
    let modal = egui::Modal::new(egui::Id::unique("import_dialog"))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(150))
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            action = match dialog {
                Dialog::Files(step) => files_step(ui, step, now, today),
                Dialog::Steam(step) => steam_step(ui, step),
                Dialog::Preview(preview) => preview_step(ui, preview),
            };
        });
    if action == DialogAction::None && modal.should_close() {
        action = DialogAction::Close;
    }
    action
}

fn heading(ui: &mut Ui, glyph: &str, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(RichText::new(glyph).font(theme::body(22.0)).color(GILT));
        ui.label(RichText::new(title).font(theme::serif(21.0)).color(PAPER));
    });
    ui.add_space(4.0);
    ui.add(Label::new(RichText::new(subtitle).color(INK_WASH)).wrap());
    ui.add_space(18.0);
}

/// One numbered instruction, with a link to the page it's about.
fn numbered(ui: &mut Ui, number: u8, text: &str, link: Option<(&str, &str)>) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 11.0, theme::RAISED);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            number.to_string(),
            theme::semibold(12.0),
            GILT,
        );
        ui.vertical(|ui| {
            ui.add_space(2.0);
            ui.add(Label::new(RichText::new(text).color(TEXT)).wrap());
            if let Some((label, url)) = link {
                ui.add_space(2.0);
                let open = theme::ghost_button(
                    RichText::new(format!("{}  {label}", icon::OPEN_EXTERNAL)).color(GILT),
                );
                if ui.add(open).on_hover_text(url).clicked() {
                    links::open(ui.ctx(), url);
                }
            }
        });
    });
    ui.add_space(12.0);
}

fn error_line(ui: &mut Ui, error: &str) {
    ui.add(
        Label::new(RichText::new(format!("{}  {error}", icon::WARNING)).color(theme::ROSE)).wrap(),
    );
}

fn files_step(ui: &mut Ui, step: &mut FilesStep, now: f64, today: Date) -> DialogAction {
    let mut action = DialogAction::None;
    let (glyph, title, about, first, second, link) = match step.source {
        Source::Goodreads => (
            icon::BOOK,
            "Import from Goodreads",
            "Brings in your shelves, ratings, reviews and reading dates.",
            "On Goodreads, open My Books, then Import and export, and choose Export Library.",
            "When the file is ready, download it. It shows up here once it's in your \
             Downloads folder.",
            ("Open Goodreads", goodreads::EXPORT_PAGE),
        ),
        Source::Letterboxd => (
            icon::FILM,
            "Import from Letterboxd",
            "Brings in your watched films, watchlist, ratings, diary dates and reviews.",
            "On Letterboxd, open Settings, then Data, and choose Export your data.",
            "Save the ZIP it gives you. It shows up here once it's in your Downloads folder.",
            ("Open Letterboxd", letterboxd::EXPORT_PAGE),
        ),
        Source::Steam | Source::Tvmaze => return DialogAction::Close,
    };
    heading(ui, glyph, title, about);
    numbered(ui, 1, first, Some(link));
    numbered(ui, 2, second, None);

    if step.found.is_empty() {
        Frame::new()
            .fill(theme::WELL)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(Spinner::new().size(14.0).color(FADED));
                    ui.add_space(4.0);
                    ui.label(RichText::new("Waiting for the download").color(INK_WASH));
                });
            });
    }
    for (index, download) in step.found.iter().enumerate() {
        let glyph = if download.name.to_lowercase().ends_with(".zip") {
            icon::FILE_ZIP
        } else {
            icon::FILE_CSV
        };
        Frame::new()
            .fill(theme::RAISED)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph).font(theme::body(24.0)).color(GILT));
                    ui.add_space(4.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let clicked = if index == 0 {
                            theme::primary_button(ui, "Import").clicked()
                        } else {
                            ui.button("Import").clicked()
                        };
                        if clicked {
                            action = DialogAction::Open(download.path.clone());
                        }
                        ui.add_space(8.0);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.add(
                                Label::new(
                                    RichText::new(&download.name)
                                        .font(theme::medium(14.0))
                                        .color(PAPER),
                                )
                                .truncate(),
                            );
                            ui.label(
                                RichText::new(downloaded(download.modified, today))
                                    .font(theme::body(12.5))
                                    .color(INK_WASH),
                            );
                        });
                    });
                });
            });
        ui.add_space(6.0);
    }
    if let Some(error) = &step.error {
        ui.add_space(8.0);
        error_line(ui, error);
    }
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Saved it somewhere else? Drag the file onto this window.")
                .font(theme::body(12.5))
                .color(FADED),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Close").clicked() {
                action = DialogAction::Close;
            }
        });
    });

    // Keep an eye on Downloads while the export is on its way.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(2));
    if action == DialogAction::None && now - step.looked_at >= 2.0 {
        action = DialogAction::LookAgain;
    }
    action
}

/// "Downloaded today at 1:14 pm", or "Downloaded 3 days ago".
fn downloaded(modified: Option<SystemTime>, today: Date) -> String {
    let Some(time) = modified.and_then(|time| Timestamp::try_from(time).ok()) else {
        return "In your Downloads folder".to_owned();
    };
    let local = time.to_zoned_datetime(TimeZone::system());
    let day = widgets::relative_date(local.date(), today);
    if matches!(day.as_str(), "Today" | "Yesterday") {
        let hour = local.hour();
        let twelve = match hour % 12 {
            0 => 12,
            other => other,
        };
        let half = if hour < 12 { "am" } else { "pm" };
        format!(
            "Downloaded {} at {twelve}:{:02} {half}",
            day.to_lowercase(),
            local.minute()
        )
    } else {
        format!("Downloaded {day}")
    }
}

fn steam_step(ui: &mut Ui, step: &mut SteamStep) -> DialogAction {
    let mut action = DialogAction::None;
    heading(
        ui,
        icon::GAME,
        "Sync with Steam",
        "Brings in your Steam games and keeps their hours up to date.",
    );
    if !step.saved_key {
        numbered(
            ui,
            1,
            "Get a Steam Web API key. Sign in, and where it asks for a domain name, enter \
             anything, such as localhost.",
            Some(("Get a key", steam::KEY_PAGE)),
        );
        numbered(
            ui,
            2,
            "In Steam's privacy settings, set Game details to Public. Steam won't share your \
             games otherwise, even with your own key.",
            Some(("Open privacy settings", steam::PRIVACY_PAGE)),
        );
    }
    let field_width = WIDTH - 120.0;
    egui::Grid::new("steam_form")
        .num_columns(2)
        .spacing([14.0, 10.0])
        .min_col_width(96.0)
        .show(ui, |ui| {
            ui.label(RichText::new("Steam key").color(INK_WASH));
            if step.saved_key {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}  Saved in {}",
                            icon::KEY,
                            secrets::steam_key_place()
                        ))
                        .color(TEXT),
                    );
                    let remove = theme::ghost_button(RichText::new("Remove").color(theme::ROSE));
                    if ui
                        .add_enabled(!step.busy, remove)
                        .on_hover_text("Deletes the key from this computer")
                        .clicked()
                    {
                        action = DialogAction::ForgetKey;
                    }
                });
            } else {
                ui.add(
                    TextEdit::singleline(&mut step.key)
                        .password(true)
                        .hint_text("32 letters and numbers")
                        .desired_width(field_width),
                );
            }
            ui.end_row();
            ui.label(RichText::new("Your profile").color(INK_WASH));
            ui.add(
                TextEdit::singleline(&mut step.profile)
                    .hint_text("Profile link, custom URL name or SteamID")
                    .desired_width(field_width),
            );
            ui.end_row();
        });
    if !step.saved_key {
        ui.add_space(8.0);
        ui.add(
            Label::new(
                RichText::new(format!(
                    "The key is kept in {}, not in your library.",
                    secrets::steam_key_place()
                ))
                .font(theme::body(12.5))
                .color(FADED),
            )
            .wrap(),
        );
    }
    if let Some(error) = &step.error {
        ui.add_space(12.0);
        error_line(ui, error);
    }
    ui.add_space(20.0);
    ui.horizontal(|ui| {
        if step.busy {
            ui.add(Spinner::new().size(16.0).color(GILT));
            ui.label(RichText::new("Reading your Steam library").color(INK_WASH));
        } else {
            let label = if step.saved_key {
                "Sync now"
            } else {
                "Connect"
            };
            let pressed_enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
            if theme::primary_button(ui, label).clicked() || pressed_enter {
                action = DialogAction::Connect;
            }
        }
        if ui.button("Cancel").clicked() {
            action = DialogAction::Close;
        }
    });
    action
}

fn preview_step(ui: &mut Ui, preview: &mut Preview) -> DialogAction {
    let mut action = DialogAction::None;
    let source = preview.batch.source;
    let noun = source.kind().label().to_lowercase();
    let count = |n: usize| plural(n, &noun);
    let (glyph, title) = match source {
        Source::Goodreads => (icon::BOOK, "Import from Goodreads"),
        Source::Letterboxd => (icon::FILM, "Import from Letterboxd"),
        Source::Steam | Source::Tvmaze => (icon::GAME, "Sync with Steam"),
    };
    heading(
        ui,
        glyph,
        title,
        &format!(
            "{} in {}",
            count(preview.batch.records.len()),
            preview.batch.origin
        ),
    );
    let plan = &preview.plan;
    if source == Source::Steam {
        let tracked = plan.updated() + plan.same();
        if tracked > 0 {
            fact(
                ui,
                GILT,
                &format!("Hours kept up to date for {} you track", count(tracked)),
            );
            ui.add_space(4.0);
        }
        let before = preview.choices;
        let options = [
            (
                Group::Recent,
                &mut preview.choices.recent,
                "played in the last two weeks, as in progress",
            ),
            (
                Group::Played,
                &mut preview.choices.played,
                "you've played before, as on hold",
            ),
            (
                Group::NeverPlayed,
                &mut preview.choices.never_played,
                "you haven't played, to your backlog",
            ),
        ];
        for (group, choice, what) in options {
            let available = preview.new_in_group.get(&group).copied().unwrap_or(0);
            if available > 0 {
                ui.checkbox(choice, format!("Add {available} {what}"));
            }
        }
        if preview.choices != before {
            action = DialogAction::Replan;
        }
        ui.add_space(6.0);
        ui.checkbox(
            &mut preview.sync_on_start,
            format!("Sync each time {APP_NAME} opens"),
        );
    } else {
        fact(ui, GILT, &plural(plan.added(), &format!("new {noun}")));
        fact(
            ui,
            theme::status_color(Status::Planned),
            &format!("{} to update", plan.updated()),
        );
        fact(ui, FADED, &format!("{} already up to date", plan.same()));
        if plan.deleted() > 0 {
            fact(
                ui,
                FADED,
                &format!(
                    "{} you deleted from the library stay deleted",
                    plan.deleted()
                ),
            );
        }
        if preview.batch.skipped > 0 {
            fact(
                ui,
                FADED,
                &format!(
                    "{} without a title skipped",
                    plural(preview.batch.skipped, "row")
                ),
            );
        }
    }

    // Updates first, as there are usually fewer; then what's new, A to Z.
    let mut changes: Vec<&Step> = plan.changes().collect();
    changes.sort_by_cached_key(|step| {
        (
            matches!(step.change, Change::Add(_)),
            crate::model::sort_key(step.title()),
        )
    });
    if !changes.is_empty() {
        ui.add_space(14.0);
        changes_list(ui, &changes);
    }

    ui.add_space(20.0);
    ui.horizontal(|ui| {
        let label = match (plan.added(), plan.updated()) {
            (0, 0) => "Done".to_owned(),
            (added, 0) => format!("Add {}", count(added)),
            (0, updated) => format!("Update {}", count(updated)),
            (added, updated) => format!("Add {added} and update {updated}"),
        };
        if theme::primary_button(ui, &label).clicked() {
            action = DialogAction::Apply;
        }
        if ui.button("Cancel").clicked() {
            action = DialogAction::Close;
        }
    });
    action
}

/// A line with a coloured dot, for the counts.
fn fact(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, color);
        ui.label(RichText::new(text).color(TEXT));
    });
}

/// Each new or changed item, and what happens to it.
fn changes_list(ui: &mut Ui, changes: &[&Step]) {
    const ROW: f32 = 30.0;
    Frame::new()
        .fill(theme::WELL)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical()
                .max_height(ROW * 7.0)
                .auto_shrink([false, true])
                .show_rows(ui, ROW, changes.len(), |ui, rows| {
                    for step in &changes[rows] {
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                        let is_new = matches!(step.change, Change::Add(_));
                        let (glyph, color) = if is_new {
                            (icon::PLUS, GILT)
                        } else {
                            (icon::PENCIL, theme::status_color(Status::Planned))
                        };
                        let painter = ui.painter_at(rect);
                        let middle = rect.left_center();
                        painter.text(middle, Align2::LEFT_CENTER, glyph, theme::body(14.0), color);
                        let summary =
                            painter.layout_no_wrap(step.summary(), theme::body(12.5), INK_WASH);
                        let summary_width = summary.size().x;
                        painter.galley(
                            // Clear of the scroll bar, which floats over the right edge.
                            rect.right_center()
                                - vec2(summary_width + 14.0, summary.size().y / 2.0),
                            summary,
                            INK_WASH,
                        );
                        let title_width = (rect.width() - summary_width - 54.0).max(40.0);
                        let mut job = egui::text::LayoutJob::simple_singleline(
                            step.title().to_owned(),
                            theme::medium(13.5),
                            PAPER,
                        );
                        job.wrap = egui::text::TextWrapping::truncate_at_width(title_width);
                        let title = painter.layout_job(job);
                        painter.galley(middle + vec2(24.0, -title.size().y / 2.0), title, PAPER);
                    }
                });
        });
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_choices_pick_groups() {
        let choices = SteamChoices::default();
        assert!(choices.includes(Group::Recent));
        assert!(!choices.includes(Group::Played));
        assert!(!choices.includes(Group::NeverPlayed));
        assert!(choices.includes(Group::Everything));
    }

    #[test]
    fn download_times_read_naturally() {
        let today = crate::platform::today();
        assert!(downloaded(Some(SystemTime::now()), today).starts_with("Downloaded today at "));
        assert_eq!(downloaded(None, today), "In your Downloads folder");
    }
}
