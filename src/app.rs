//! The main window: toolbar, filters, library view, editor panel and dialogs.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, Frame, Key, KeyboardShortcut, Label,
    LayerId, Layout, Margin, Modifiers, Order, RichText, Spinner, Stroke, StrokeKind, TextEdit, Ui,
    containers::menu::MenuButton, pos2, vec2,
};
use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

use crate::{
    APP_NAME,
    cover_art::{CoverArt, CoverSetup, Picker},
    covers::{
        self, CoverEvent, Details, Hint,
        http::{HttpClient, is_secure},
    },
    db::{Database, Undo},
    editor::{CoverView, Editor, EditorAction, Extras, PickerView},
    episodes::Guide,
    export,
    import::{
        Batch, Fields, Group, Link, Source, files,
        merge::{self, Change, Plan},
        steam::{self, SteamError},
    },
    import_view::{self, Dialog, DialogAction, FilesStep, Preview, SteamChoices, SteamStep},
    links,
    model::{Item, MediaKind, Status},
    platform,
    query::{self, Filter, SortKey},
    samples, secrets,
    stats::{self, Span},
    stats_view,
    theme::{self, FADED, GILT, INK_WASH, PAPER, Segment, icon},
    updates::{self, Release},
    views::{self, EmptyAction, ViewAction},
};

const OFFLINE: &str = "Solander won't use the internet at all: no covers, episode guides, \
     Steam sync or update checks. Everything else works as usual.";

const COVER_SOURCES: &str = "Looks up cover art on Open Library (books), Apple (films, and \
     books Open Library doesn't have), TVmaze (TV shows) and Steam (games), plus episode guides \
     from TVmaze. Only the title is sent, plus the author for books, or the ISBN or Steam app id \
     of an imported item.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    #[default]
    Table,
    Cards,
    Posters,
    /// What you plan to get to, a ranked list for each kind.
    Backlog,
    /// What you finished in a year, and how you rated it.
    Stats,
}

/// Settings remembered between sessions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub filter: Filter,
    pub view: ViewMode,
    /// Kinds, statuses and yearly totals in a left sidebar instead of tabs.
    pub sidebar: bool,
    /// Look covers up online automatically.
    pub find_covers: bool,
    /// Never use the internet, whatever the other settings say.
    pub offline: bool,
    pub steam: SteamPrefs,
    pub stats_span: Span,
    pub updates: UpdatePrefs,
    /// Shows from before episode guides have been looked up to link them.
    pub shows_linked: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            filter: Filter::default(),
            view: ViewMode::default(),
            sidebar: false,
            find_covers: true,
            offline: false,
            steam: SteamPrefs::default(),
            stats_span: Span::default(),
            updates: UpdatePrefs::default(),
            shows_linked: false,
        }
    }
}

/// Whether to look for new versions, and what the last look found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatePrefs {
    /// Ask GitHub once a day whether there's a newer version.
    pub check: bool,
    pub checked_on: Option<Date>,
    /// The newest release the last check found.
    pub latest: Option<Release>,
    /// The release you've seen offered in the menu, so its dot can go.
    pub seen: Option<String>,
}

impl Default for UpdatePrefs {
    fn default() -> Self {
        Self {
            check: true,
            checked_on: None,
            latest: None,
            seen: None,
        }
    }
}

/// Steam settings. The key itself is kept by [`secrets`], never here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamPrefs {
    /// Your profile as you typed it.
    pub profile: String,
    /// The SteamID it led to, once a sync has worked.
    pub steam_id: String,
    pub choices: SteamChoices,
    pub sync_on_start: bool,
}

impl Default for SteamPrefs {
    fn default() -> Self {
        Self {
            profile: String::new(),
            steam_id: String::new(),
            choices: SteamChoices::default(),
            sync_on_start: true,
        }
    }
}

/// A Steam sync running in the background.
struct SteamJob {
    results: mpsc::Receiver<Result<steam::Library, SteamError>>,
    /// The sync when the app opens: applied without asking, and only
    /// mentioned if it changed something.
    quiet: bool,
    /// A newly entered key, saved once it's shown to work.
    new_key: Option<String>,
    /// The profile as typed, remembered once it works.
    profile: String,
}

/// Where to go once any unsaved edits have been dealt with.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Open(i64),
    New(MediaKind),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Confirm {
    Delete(i64),
    Discard(Next),
}

#[derive(Default)]
struct Toast {
    text: String,
    is_error: bool,
    /// In place of the usual tick or warning sign.
    icon: Option<&'static str>,
    /// A file the toast offers to show in Explorer.
    reveal: Option<PathBuf>,
    /// Offers to undo the import it reports.
    undo: bool,
    /// A web page the toast offers to open: (button label, address).
    link: Option<(String, String)>,
    expires_at: Option<f64>,
}

pub struct TrackerApp {
    db: Option<Database>,
    load_error: Option<String>,
    /// The newest backup, to offer if the library can't be opened.
    last_backup: Option<PathBuf>,
    db_path: PathBuf,
    items: Vec<Item>,
    prefs: Prefs,
    /// Indices into `items`, filtered and sorted.
    visible: Vec<usize>,
    selected: Option<i64>,
    editor: Option<Editor>,
    confirm: Option<Confirm>,
    toast: Option<Toast>,
    focus_search: bool,
    /// An item to scroll into view on the next frame, after moving with the keyboard.
    reveal: Option<i64>,
    today: Date,
    /// Shared with everything that can reach the internet, which it stops at
    /// once when it's on. Kept in step with `prefs.offline`.
    offline: Arc<AtomicBool>,
    /// Settings are saved every half a minute and on closing. This asks for
    /// it straight away.
    save_now: bool,
    /// `None` when covers are switched off entirely (as in some demo runs).
    art: Option<CoverArt>,
    /// Where imported items came from.
    links: Vec<Link>,
    import: Option<Dialog>,
    steam_job: Option<SteamJob>,
    /// Seconds since the app started, as of this frame.
    now: f64,
    /// TVmaze episode guides for shows, by item, fetched each session.
    guides: HashMap<i64, Guide>,
    /// Shows whose guide has been asked for this session.
    guides_asked: HashSet<i64>,
    /// Shows whose guide couldn't be fetched. Opening one asks again.
    guides_failed: HashSet<i64>,
    /// Shows looked up this session to link them to a guide.
    shows_looked_up: HashSet<i64>,
    /// How to undo the last import, while its message offers to.
    undo: Option<Undo>,
    /// A look for new versions under way.
    update_check: Option<mpsc::Receiver<Result<Option<Release>, String>>>,
}

impl TrackerApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        db: Result<Database, String>,
        db_path: PathBuf,
        prefs: Prefs,
        covers: Option<CoverSetup>,
    ) -> Self {
        theme::apply(&cc.egui_ctx);
        let loaded = db.and_then(|db| match (db.items(), db.links()) {
            (Ok(items), Ok(links)) => Ok((db, items, links)),
            (Err(error), _) | (_, Err(error)) => Err(error.to_string()),
        });
        let (db, items, links, load_error) = match loaded {
            Ok((db, items, links)) => (Some(db), items, links, None),
            Err(error) => (None, Vec::new(), Vec::new(), Some(error)),
        };
        let last_backup = load_error
            .is_some()
            .then(|| platform::newest_backup(&platform::backups_dir(&db_path)))
            .flatten();
        let offline = Arc::new(AtomicBool::new(prefs.offline));
        let art = covers
            .map(|setup| CoverArt::new(setup, HttpClient::new(offline.clone()), &cc.egui_ctx));
        let mut app = Self {
            db,
            load_error,
            last_backup,
            db_path,
            items,
            prefs,
            visible: Vec::new(),
            selected: None,
            editor: None,
            confirm: None,
            toast: None,
            focus_search: false,
            reveal: None,
            today: platform::today(),
            offline,
            save_now: false,
            art,
            links,
            import: None,
            steam_job: None,
            now: 0.0,
            guides: HashMap::new(),
            guides_asked: HashSet::new(),
            guides_failed: HashSet::new(),
            shows_looked_up: HashSet::new(),
            undo: None,
            update_check: None,
        };
        app.back_up();
        app.refresh_hints();
        app.refilter();
        app.start_online_work(&cc.egui_ctx);
        app
    }

    /// What the app does over the internet without being asked: episode
    /// guides, missing covers, a Steam sync and a look for a new version.
    fn start_online_work(&mut self, ctx: &egui::Context) {
        if self.prefs.offline {
            return;
        }
        // With lookups off, a show's guide only comes when you open it.
        if self.prefs.find_covers {
            self.fetch_guides();
            self.queue_missing_covers(false);
            self.link_older_shows();
        }
        if self.prefs.steam.sync_on_start
            && !self.prefs.steam.steam_id.is_empty()
            && self.db.is_some()
        {
            self.start_steam_sync(ctx, true);
        }
        self.check_for_updates(ctx);
    }

    /// Follows the "Stay offline" switch.
    fn set_offline(&mut self, offline: bool, ctx: &egui::Context) {
        self.prefs.offline = offline;
        self.offline.store(offline, Ordering::SeqCst);
        // So that a crash can't leave it to come back online next time.
        self.save_now = true;
        if !offline {
            for id in self.guides_failed.drain() {
                self.guides_asked.remove(&id);
            }
            self.start_online_work(ctx);
        }
    }

    pub fn load_prefs(cc: &eframe::CreationContext<'_>) -> Prefs {
        cc.storage
            .and_then(|storage| eframe::get_value(storage, eframe::APP_KEY))
            .unwrap_or_default()
    }

    /// Opens the editor on the first item with this title. Used by the demo.
    pub fn open_titled(&mut self, title: &str) -> bool {
        let id = self
            .items
            .iter()
            .find(|item| item.title.eq_ignore_ascii_case(title))
            .and_then(|item| item.id);
        if let Some(id) = id {
            self.go(Next::Open(id));
        }
        id.is_some()
    }

    fn refilter(&mut self) {
        self.visible = match self.prefs.view {
            ViewMode::Backlog => self.prefs.filter.backlog(&self.items),
            ViewMode::Stats => self.prefs.filter.everything(&self.items),
            _ => self.prefs.filter.apply(&self.items),
        };
    }

    fn title_of(&self, id: i64) -> &str {
        self.items
            .iter()
            .find(|item| item.id == Some(id))
            .map_or("this item", |item| item.title.as_str())
    }

    fn item(&self, id: Option<i64>) -> Option<&Item> {
        let id = id?;
        self.items.iter().find(|item| item.id == Some(id))
    }

    // ----- Actions -----

    /// Moves to another item (or closes the editor), asking first if there are unsaved edits.
    fn request(&mut self, next: Next) {
        if let (Next::Open(id), Some(editor)) = (next, &self.editor)
            && editor.item_id() == Some(id)
        {
            return;
        }
        if self.editor.as_ref().is_some_and(Editor::is_dirty) {
            self.confirm = Some(Confirm::Discard(next));
        } else {
            self.go(next);
        }
    }

    fn go(&mut self, next: Next) {
        if let Some(art) = self.art.as_mut() {
            art.picker = None;
        }
        match next {
            Next::Open(id) => {
                if self.guides_failed.remove(&id) {
                    self.guides_asked.remove(&id);
                }
                if let Some(item) = self.items.iter().find(|item| item.id == Some(id)) {
                    self.editor = Some(Editor::edit(item));
                    self.selected = Some(id);
                }
            }
            Next::New(kind) => {
                self.editor = Some(Editor::new_item(kind));
                self.selected = None;
            }
            Next::Close => self.editor = None,
        }
    }

    fn new_item_kind(&self) -> MediaKind {
        self.prefs.filter.kind.unwrap_or(MediaKind::Book)
    }

    fn save_editor(&mut self) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let mut item = match editor.build() {
            Ok(item) => item,
            Err(message) => {
                editor.error = Some(message);
                return;
            }
        };
        let Some(db) = &self.db else {
            return;
        };
        // The editor's copy can predate a cover that arrived while it was open.
        let previous = item
            .id
            .and_then(|id| self.items.iter().find(|existing| existing.id == Some(id)))
            .cloned();
        let look_up_cover = match &previous {
            Some(old) => {
                item.cover = old.cover.clone();
                item.cover_locked = old.cover_locked;
                item.cover_checked_at = old.cover_checked_at;
                old.cover_query_differs(&item) && !old.cover_locked
            }
            None => true,
        };
        match db.save(&mut item) {
            Ok(()) => {
                if look_up_cover
                    && previous.is_some()
                    && let Some(id) = item.id
                {
                    // A new title or year deserves a fresh look, even if the last one found nothing.
                    item.cover_checked_at = None;
                    let _ = db.set_cover_checked(id, None);
                }
                if look_up_cover
                    && self.prefs.find_covers
                    && let Some(art) = self.art.as_mut()
                {
                    art.find(&item, previous.is_some(), true);
                }
                let message = format!("Saved “{}”", item.title);
                self.selected = item.id;
                match self
                    .items
                    .iter_mut()
                    .find(|existing| existing.id == item.id)
                {
                    Some(existing) => *existing = item,
                    None => self.items.push(item),
                }
                self.editor = None;
                self.refilter();
                self.notify(message);
            }
            Err(error) => self.notify_error(format!("Couldn't save: {error}")),
        }
    }

    /// Applies a change picked from an item's right-click menu and saves it
    /// straight away. `change` returns false if there was nothing to change.
    fn quick_change(&mut self, id: i64, change: impl FnOnce(&mut Item, Date) -> bool) {
        let editing = self.editor.as_ref().and_then(Editor::item_id) == Some(id);
        if editing && self.editor.as_ref().is_some_and(Editor::is_dirty) {
            let title = self.title_of(id).to_owned();
            self.notify_error(format!("Save or discard your edits to “{title}” first."));
            return;
        }
        let (Some(db), Some(before)) = (&self.db, self.item(Some(id)).cloned()) else {
            return;
        };
        let mut item = before.clone();
        if !change(&mut item, self.today) {
            return;
        }
        if let Err(error) = db.save(&mut item) {
            self.notify_error(format!("Couldn't save: {error}"));
            return;
        }
        let message = if item.times_finished() > before.times_finished()
            && before.status == Status::Finished
        {
            format!(
                "Finished “{}” again: {} times now",
                item.title,
                item.times_finished()
            )
        } else if item.status == Status::Finished && before.status != Status::Finished {
            format!("Finished “{}”", item.title)
        } else if item.status == Status::InProgress && before.status == Status::Planned {
            format!("Started “{}”", item.title)
        } else if item.status != before.status {
            format!(
                "Marked “{}” as {}",
                item.title,
                item.status.label().to_lowercase()
            )
        } else {
            let progress = item.progress_text().unwrap_or_default();
            format!("“{}”: {progress}", item.title)
        };
        if editing {
            self.editor = Some(Editor::edit(&item));
        }
        if let Some(existing) = self
            .items
            .iter_mut()
            .find(|existing| existing.id == Some(id))
        {
            *existing = item;
        }
        self.refilter();
        self.notify(message);
    }

    /// Saves a kind's backlog in a new order.
    fn reorder_backlog(&mut self, kind: MediaKind, ids: &[i64]) {
        let Some(db) = &self.db else {
            return;
        };
        if let Err(error) = db.reorder_backlog(kind, ids) {
            self.notify_error(format!("Couldn't reorder the backlog: {error}"));
            return;
        }
        for (position, id) in ids.iter().enumerate() {
            if let Some(item) = self.items.iter_mut().find(|item| item.id == Some(*id)) {
                item.backlog_rank = Some(position as i64 + 1);
            }
        }
        self.refilter();
    }

    /// Moves the selected plan one place up (`step` -1) or down (1) its backlog.
    fn nudge_plan(&mut self, step: isize) {
        let Some(item) = self.item(self.selected) else {
            return;
        };
        let (Some(id), kind) = (item.id, item.kind) else {
            return;
        };
        if item.status != Status::Planned {
            return;
        }
        let order: Vec<i64> = query::backlog_order(&self.items, kind)
            .into_iter()
            .filter_map(|index| self.items[index].id)
            .collect();
        let Some(position) = order.iter().position(|&other| other == id) else {
            return;
        };
        let target = if step > 0 {
            position + 2
        } else if position > 0 {
            position - 1
        } else {
            return;
        };
        let reordered = query::moved(&order, id, target);
        if reordered != order {
            self.reveal = Some(id);
            self.reorder_backlog(kind, &reordered);
        }
    }

    /// Selects the next (`step` 1) or previous (`step` -1) item in the list,
    /// and opens it if the editor is open.
    fn move_selection(&mut self, step: isize) {
        let Some(last) = self.visible.len().checked_sub(1) else {
            return;
        };
        let position = self.selected.and_then(|id| {
            self.visible
                .iter()
                .position(|&index| self.items[index].id == Some(id))
        });
        let next = match position {
            Some(position) => position.saturating_add_signed(step).min(last),
            None if step > 0 => 0,
            None => last,
        };
        let Some(id) = self.items[self.visible[next]].id else {
            return;
        };
        self.reveal = Some(id);
        if self.editor.is_some() {
            self.request(Next::Open(id));
        } else {
            self.selected = Some(id);
        }
    }

    fn delete(&mut self, id: i64) {
        let Some(db) = &self.db else {
            return;
        };
        let title = self.title_of(id).to_owned();
        let cover = self.item(Some(id)).and_then(|item| item.cover.clone());
        match db.delete(id) {
            Ok(()) => {
                self.items.retain(|item| item.id != Some(id));
                for link in &mut self.links {
                    if link.item_id == Some(id) {
                        link.item_id = None;
                    }
                }
                self.refresh_hints();
                if self.editor.as_ref().and_then(Editor::item_id) == Some(id) {
                    self.editor = None;
                }
                if self.selected == Some(id) {
                    self.selected = None;
                }
                if let Some(cover) = cover {
                    self.forget_cover(&cover.file);
                }
                self.refilter();
                self.notify(format!("Deleted “{title}”"));
            }
            Err(error) => self.notify_error(format!("Couldn't delete: {error}")),
        }
    }

    fn export_csv(&mut self) {
        let path = export::next_export_path(&platform::export_dir(), self.today);
        let mut items: Vec<&Item> = self.items.iter().collect();
        items.sort_by_cached_key(|item| (item.kind, item.sort_title()));
        match export::write_csv(items, &path) {
            Ok(count) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.toast = Some(Toast {
                    text: format!("Exported {} to {name}", plural(count, "item")),
                    reveal: Some(path.clone()),
                    ..Toast::default()
                });
            }
            Err(error) => self.notify_error(format!("Couldn't export: {error}")),
        }
    }

    fn add_samples(&mut self) {
        let Some(db) = &self.db else {
            return;
        };
        let mut samples = samples::sample_items(self.today);
        match db.insert_all(&mut samples) {
            Ok(()) => {
                let count = samples.len();
                self.items.extend(samples);
                self.refilter();
                if self.prefs.find_covers {
                    self.queue_missing_covers(false);
                }
                self.notify(format!(
                    "Added {count} sample items. Delete them whenever you like."
                ));
            }
            Err(error) => self.notify_error(format!("Couldn't add samples: {error}")),
        }
    }

    fn reveal_library(&mut self) {
        if let Err(error) = platform::reveal(&self.db_path) {
            self.notify_error(format!("Couldn't open the folder: {error}"));
        }
    }

    /// Opens the backups folder with the newest one selected.
    fn reveal_backups(&mut self) {
        let backups = platform::backups_dir(&self.db_path);
        let newest = platform::newest_backup(&backups);
        if let Err(error) = platform::reveal(newest.as_deref().unwrap_or(&backups)) {
            self.notify_error(format!("Couldn't open the folder: {error}"));
        }
    }

    fn notify(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            ..Toast::default()
        });
    }

    fn notify_error(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            is_error: true,
            ..Toast::default()
        });
    }

    // ----- Updates -----

    /// Asks GitHub about new versions in the background, at most once a day.
    fn check_for_updates(&mut self, ctx: &egui::Context) {
        let Some(repository) = updates::repository() else {
            return;
        };
        let wanted = self.prefs.updates.check
            && !self.prefs.offline
            && self.update_check.is_none()
            && self.prefs.updates.checked_on != Some(self.today);
        if !wanted {
            return;
        }
        let (send, results) = mpsc::channel();
        let ctx = ctx.clone();
        let base = updates::api_base();
        let http = HttpClient::new(self.offline.clone());
        thread::spawn(move || {
            let found = updates::latest(&http, &base, &repository);
            let _ = send.send(found);
            ctx.request_repaint();
        });
        self.update_check = Some(results);
    }

    fn poll_update_check(&mut self) {
        let Some(results) = &self.update_check else {
            return;
        };
        let result = match results.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("the check stopped".to_owned()),
        };
        self.update_check = None;
        // A check that fails (when you're offline, say) quietly tries again
        // next time the app starts.
        let Ok(latest) = result else {
            return;
        };
        let prefs = &mut self.prefs.updates;
        prefs.checked_on = Some(self.today);
        let news = latest
            .as_ref()
            .filter(|release| {
                release.is_newer_than(updates::CURRENT) && prefs.latest.as_ref() != Some(*release)
            })
            .cloned();
        prefs.latest = latest;
        if let (Some(release), Some(repository)) = (news, updates::repository())
            && self.toast.is_none()
        {
            self.toast = Some(Toast {
                text: format!("{APP_NAME} {} is out", release.version()),
                icon: Some(icon::ARROW_CIRCLE_UP),
                link: Some(("See what's new".to_owned(), release.page(&repository))),
                ..Toast::default()
            });
        }
    }

    /// A newer version than this one, if the last check found one.
    fn available_update(&self) -> Option<&Release> {
        updates::repository()?;
        let prefs = &self.prefs.updates;
        prefs
            .latest
            .as_ref()
            .filter(|release| prefs.check && release.is_newer_than(updates::CURRENT))
    }

    // ----- Imports -----

    fn open_import(&mut self, source: Source) {
        self.import = Some(match source {
            Source::Steam => Dialog::Steam(SteamStep {
                key: String::new(),
                saved_key: secrets::steam_key().is_some(),
                profile: self.prefs.steam.profile.clone(),
                busy: false,
                error: None,
            }),
            source => Dialog::Files(FilesStep {
                source,
                found: files::find_downloads(&platform::downloads_dir(), source),
                looked_at: self.now,
                error: None,
            }),
        });
    }

    fn import_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.import.as_mut() else {
            return;
        };
        match import_view::show(ctx, dialog, self.now, self.today) {
            DialogAction::None => {}
            // A Steam sync still running finishes quietly and is dropped.
            DialogAction::Close => self.import = None,
            DialogAction::Open(path) => self.read_export(&[path]),
            DialogAction::LookAgain => {
                if let Some(Dialog::Files(step)) = self.import.as_mut() {
                    step.found = files::find_downloads(&platform::downloads_dir(), step.source);
                    step.looked_at = self.now;
                }
            }
            DialogAction::Connect => self.start_steam_sync(ctx, false),
            DialogAction::ForgetKey => {
                let result = secrets::forget_steam_key();
                if let Some(Dialog::Steam(step)) = self.import.as_mut() {
                    match result {
                        Ok(()) => {
                            step.saved_key = false;
                            step.key.clear();
                            step.error = None;
                        }
                        Err(error) => {
                            step.error = Some(format!("Couldn't remove the key: {error}"))
                        }
                    }
                }
            }
            DialogAction::Replan => {
                if let Some(Dialog::Preview(preview)) = &self.import {
                    let plan = self.plan_for(&preview.batch, preview.choices);
                    if let Some(Dialog::Preview(preview)) = self.import.as_mut() {
                        preview.plan = plan;
                    }
                }
            }
            DialogAction::Apply => {
                if let Some(Dialog::Preview(preview)) = self.import.take() {
                    if preview.batch.source == Source::Steam {
                        self.prefs.steam.choices = preview.choices;
                        self.prefs.steam.sync_on_start = preview.sync_on_start;
                    }
                    // Worked out again in case anything changed while you looked.
                    let plan = self.plan_for(&preview.batch, preview.choices);
                    if !self.apply_import(&preview.batch, &plan, false) {
                        self.import = Some(Dialog::Preview(preview));
                    }
                }
            }
        }
    }

    /// Reads dropped or chosen export files and shows what importing them would do.
    fn read_export(&mut self, paths: &[PathBuf]) {
        match files::read_paths(paths) {
            Ok(batch) if batch.records.is_empty() => {
                self.import_error(format!("There's nothing to import in {}.", batch.origin));
            }
            Ok(batch) => self.show_preview(batch),
            Err(error) => self.import_error(error),
        }
    }

    fn import_error(&mut self, error: String) {
        if let Some(Dialog::Files(step)) = self.import.as_mut() {
            step.error = Some(error);
        } else {
            self.import = None;
            self.notify_error(error);
        }
    }

    fn plan_for(&self, batch: &Batch, choices: SteamChoices) -> Plan {
        merge::plan(batch, &self.items, &self.links, |record| {
            choices.includes(record.group)
        })
    }

    fn show_preview(&mut self, batch: Batch) {
        let choices = self.prefs.steam.choices;
        let plan = self.plan_for(&batch, choices);
        let mut new_in_group = HashMap::new();
        if batch.source == Source::Steam {
            // How many of each group could be added, whatever's ticked now.
            let groups: HashMap<&str, Group> = batch
                .records
                .iter()
                .map(|record| (record.ext_id.as_str(), record.group))
                .collect();
            let everything = merge::plan(&batch, &self.items, &self.links, |_| true);
            for step in &everything.steps {
                if matches!(step.change, Change::Add(_))
                    && let Some(&group) = groups.get(step.ext_id.as_str())
                {
                    *new_in_group.entry(group).or_insert(0) += 1;
                }
            }
        }
        self.import = Some(Dialog::Preview(Preview {
            batch,
            plan,
            choices,
            new_in_group,
            sync_on_start: self.prefs.steam.sync_on_start,
        }));
    }

    /// Saves an import. Returns false if it couldn't be saved.
    fn apply_import(&mut self, batch: &Batch, plan: &Plan, quiet: bool) -> bool {
        let Some(db) = &self.db else {
            return false;
        };
        let source = batch.source;
        let (saved, undo) = match db.apply_plan(source, plan) {
            Ok(applied) => applied,
            Err(error) => {
                self.notify_error(format!("Couldn't import: {error}"));
                return false;
            }
        };
        let links = db.links();
        if let Ok(links) = links {
            self.links = links;
        }
        let reopen = self
            .editor
            .as_ref()
            .filter(|editor| !editor.is_dirty())
            .and_then(Editor::item_id);
        for mut item in saved {
            match self
                .items
                .iter_mut()
                .find(|existing| existing.id == item.id)
            {
                Some(existing) => {
                    // A cover may have arrived since the plan was made.
                    item.cover = existing.cover.clone();
                    item.cover_locked = existing.cover_locked;
                    item.cover_checked_at = existing.cover_checked_at;
                    *existing = item;
                }
                None => self.items.push(item),
            }
        }
        if let Some(editor) = reopen.and_then(|id| self.item(Some(id))).map(Editor::edit) {
            self.editor = Some(editor);
        }
        self.refresh_hints();
        if !quiet {
            self.prefs.filter.clear();
            self.prefs.filter.kind = Some(source.kind());
        }
        self.refilter();
        if self.prefs.find_covers {
            self.queue_missing_covers(false);
        }
        let noun = source.kind().label().to_lowercase();
        let message = match (plan.added(), plan.updated()) {
            (0, 0) => format!("Everything from {} was already up to date", source.name()),
            (added, 0) => format!("Added {} from {}", plural(added, &noun), source.name()),
            (0, updated) => format!("Updated {} from {}", plural(updated, &noun), source.name()),
            (added, updated) => format!(
                "Added {} and updated {updated} from {}",
                plural(added, &noun),
                source.name()
            ),
        };
        if !quiet || plan.added() + plan.updated() > 0 {
            self.notify(message);
            if undo.changes_anything()
                && let Some(toast) = self.toast.as_mut()
            {
                toast.undo = true;
                self.undo = Some(undo);
            }
        }
        true
    }

    /// Puts the library back as it was before the last import.
    fn undo_import(&mut self) {
        let (Some(db), Some(undo)) = (&self.db, self.undo.take()) else {
            return;
        };
        if let Err(error) = db.undo_import(&undo) {
            self.notify_error(format!("Couldn't undo the import: {error}"));
            return;
        }
        let gone: Vec<String> = self
            .items
            .iter()
            .filter(|item| item.id.is_some_and(|id| undo.added().contains(&id)))
            .filter_map(|item| item.cover.as_ref().map(|cover| cover.file.clone()))
            .collect();
        match (db.items(), db.links()) {
            (Ok(items), Ok(links)) => {
                self.items = items;
                self.links = links;
            }
            (Err(error), _) | (_, Err(error)) => {
                self.notify_error(format!("Couldn't reload the library: {error}"));
                return;
            }
        }
        for file in gone {
            self.forget_cover(&file);
        }
        if self.item(self.selected).is_none() {
            self.selected = None;
        }
        let editing = self.editor.as_ref().and_then(Editor::item_id);
        if let Some(id) = editing {
            self.editor = self.item(Some(id)).map(Editor::edit);
        }
        self.refresh_hints();
        self.refilter();
        self.notify("Import undone");
    }

    /// Keeps a copy of the library from each day you open the app, for the
    /// last two weeks.
    fn back_up(&mut self) {
        const KEEP: usize = 14;
        let Some(db) = &self.db else {
            return;
        };
        // Nothing to keep yet in a new, empty library.
        if !self.db_path.is_file() || self.items.is_empty() {
            return;
        }
        let dir = platform::backups_dir(&self.db_path);
        let path = dir.join(format!("library-{}.db", self.today));
        if path.exists() {
            return;
        }
        let result = fs::create_dir_all(&dir)
            .map_err(|error| error.to_string())
            .and_then(|()| db.back_up_to(&path).map_err(|error| error.to_string()))
            .and_then(|()| platform::prune_backups(&dir, KEEP).map_err(|error| error.to_string()));
        if let Err(error) = result {
            self.notify_error(format!("Couldn't back up the library: {error}"));
        }
    }

    /// Reads the Steam library in the background: with the saved key and
    /// profile when `quiet`, else with what's in the Steam form.
    fn start_steam_sync(&mut self, ctx: &egui::Context, quiet: bool) {
        if self.prefs.offline {
            if let Some(Dialog::Steam(step)) = self.import.as_mut() {
                step.error = Some("Turn off “Stay offline” in the menu to sync.".to_owned());
            }
            return;
        }
        let saved = &self.prefs.steam;
        let (key, new_key, profile, lookup) = if quiet {
            let Some(key) = secrets::steam_key() else {
                return;
            };
            let lookup = if saved.steam_id.is_empty() {
                saved.profile.clone()
            } else {
                saved.steam_id.clone()
            };
            (key, None, String::new(), lookup)
        } else {
            let Some(Dialog::Steam(step)) = self.import.as_mut() else {
                return;
            };
            if let Some(job) = self.steam_job.as_mut() {
                // The sync from opening the app is still going: show its result here.
                job.quiet = false;
                step.busy = true;
                return;
            }
            let typed = step.key.trim().to_owned();
            let Some(key) = Some(typed.clone())
                .filter(|key| !key.is_empty())
                .or_else(secrets::steam_key)
            else {
                step.error = Some(SteamError::NoKey.to_string());
                return;
            };
            let profile = step.profile.trim().to_owned();
            // A profile looked up before needn't be looked up again.
            let lookup = if profile == saved.profile && !saved.steam_id.is_empty() {
                saved.steam_id.clone()
            } else {
                profile.clone()
            };
            step.busy = true;
            step.error = None;
            (key, (!typed.is_empty()).then_some(typed), profile, lookup)
        };
        if self.steam_job.is_some() {
            return;
        }
        let (sender, results) = mpsc::channel();
        let api = steam_api();
        let http = HttpClient::new(self.offline.clone());
        let wake = ctx.clone();
        thread::spawn(move || {
            let _ = sender.send(steam::fetch(&http, &api, &key, &lookup));
            wake.request_repaint();
        });
        self.steam_job = Some(SteamJob {
            results,
            quiet,
            new_key,
            profile,
        });
    }

    fn poll_steam(&mut self) {
        let Some(job) = &self.steam_job else {
            return;
        };
        let result = match job.results.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(SteamError::Network(
                "the sync stopped unexpectedly".to_owned(),
            )),
        };
        let Some(job) = self.steam_job.take() else {
            return;
        };
        match result {
            Ok(library) => {
                if let Some(key) = &job.new_key
                    && let Err(error) = secrets::save_steam_key(key)
                {
                    self.notify_error(format!("Couldn't save the Steam key: {error}"));
                }
                self.prefs.steam.steam_id = library.steam_id.clone();
                if !job.profile.is_empty() {
                    self.prefs.steam.profile = job.profile.clone();
                }
                let batch = steam::batch(&library);
                if job.quiet {
                    let plan = self.plan_for(&batch, self.prefs.steam.choices);
                    self.apply_import(&batch, &plan, true);
                } else if matches!(self.import, Some(Dialog::Steam(_))) {
                    self.show_preview(batch);
                }
            }
            Err(error) => {
                if job.quiet {
                    // Going offline partway through isn't worth a message.
                    if !self.prefs.offline {
                        self.notify_error(error.to_string());
                    }
                } else if let Some(Dialog::Steam(step)) = self.import.as_mut() {
                    step.busy = false;
                    step.error = Some(error.to_string());
                }
            }
        }
    }

    /// Imported ids that pin down covers: ISBNs and Steam app ids.
    fn refresh_hints(&mut self) {
        let Some(art) = self.art.as_mut() else {
            return;
        };
        let hints = self
            .links
            .iter()
            .filter_map(|link| {
                let id = link.item_id?;
                let hint = match link.source {
                    Source::Goodreads => Hint::Isbn(link.hint.clone()?),
                    Source::Steam => Hint::SteamApp(link.ext_id.parse().ok()?),
                    Source::Letterboxd | Source::Tvmaze => return None,
                };
                Some((id, hint))
            })
            .collect();
        art.set_hints(hints);
    }

    // ----- Covers -----

    /// Queues lookups for items without a cover. Normally skips ones tried
    /// recently; `force` tries every item that hasn't had its cover removed.
    fn queue_missing_covers(&mut self, force: bool) {
        if self.prefs.offline {
            return;
        }
        let Some(art) = self.art.as_mut() else {
            return;
        };
        let now = Timestamp::now();
        for item in &self.items {
            let wanted = if force {
                item.id.is_some() && item.cover.is_none() && !item.cover_locked
            } else {
                item.wants_cover_lookup(now)
            };
            if wanted && !item.id.is_some_and(|id| art.is_busy(id)) {
                art.find(item, false, false);
            }
        }
    }

    fn handle_cover_events(&mut self, ctx: &egui::Context) {
        let events = match self.art.as_mut() {
            Some(art) => art.poll(ctx),
            None => return,
        };
        for event in events {
            self.apply_cover_event(event);
        }
    }

    /// Records a lookup result in the library. Covers you picked or removed
    /// yourself are never replaced by automatic lookups.
    fn apply_cover_event(&mut self, event: CoverEvent) {
        let now = Timestamp::now();
        let mut unused_files = Vec::new();
        let mut repairs = Vec::new();
        let mut message = None;
        let mut failure = None;
        let mut found_details = None;
        match event {
            CoverEvent::Found {
                id,
                cover,
                replace,
                user,
                chosen,
                details,
            } => match self.items.iter_mut().find(|item| item.id == Some(id)) {
                // Deleted while the lookup ran.
                None => unused_files.push(cover.file),
                Some(item) => {
                    let keep_existing =
                        !chosen && (item.cover_locked || (item.cover.is_some() && !replace));
                    if keep_existing {
                        if item
                            .cover
                            .as_ref()
                            .is_none_or(|kept| kept.file != cover.file)
                        {
                            unused_files.push(cover.file);
                        }
                    } else {
                        let new_file = cover.file.clone();
                        if let Some(old) = item.cover.replace(cover)
                            && old.file != new_file
                        {
                            unused_files.push(old.file);
                        }
                        item.cover_locked = chosen;
                        if user {
                            message = Some(format!("New cover for “{}”", item.title));
                        }
                    }
                    item.cover_checked_at = Some(now);
                    if let Some(db) = &self.db
                        && let Err(error) = db.set_cover(
                            id,
                            item.cover.as_ref(),
                            item.cover_locked,
                            item.cover_checked_at,
                        )
                    {
                        failure = Some(format!("Couldn't save the cover: {error}"));
                    }
                    if let Some(details) = details {
                        found_details = Some((id, details));
                    }
                }
            },
            CoverEvent::Guide { id, show, guide } => match guide {
                Ok(guide) => self.use_guide(id, show, guide),
                // No connection, say: tried again next time the show is opened.
                Err(_) => {
                    self.guides_failed.insert(id);
                }
            },
            CoverEvent::NotFound { id, user } => {
                if let Some(item) = self.items.iter_mut().find(|item| item.id == Some(id)) {
                    item.cover_checked_at = Some(now);
                    if let Some(db) = &self.db {
                        let _ = db.set_cover_checked(id, Some(now));
                    }
                    if user {
                        message = Some(format!(
                            "No confident match for “{}”. Try Choose... or an image link.",
                            item.title
                        ));
                    }
                }
            }
            CoverEvent::Failed {
                message: error,
                user,
                ..
            } => {
                // Background failures (offline, say) stay quiet and are retried next launch.
                if user {
                    failure = Some(error);
                }
            }
            CoverEvent::LoadFailed { file } => {
                // The cover file is gone or unreadable: the covers folder was
                // cleared, say, or only the library was copied to another PC.
                if let Some(art) = self.art.as_mut() {
                    art.discard(&file);
                }
                for item in &mut self.items {
                    let Some(id) = item.id else { continue };
                    if item.cover.as_ref().is_none_or(|cover| cover.file != file) {
                        continue;
                    }
                    let picked_link = item.cover_locked
                        && item.cover.as_ref().is_some_and(|cover| cover.url.is_some());
                    if picked_link {
                        // A cover you picked: fetch the same picture again. The
                        // record stays, so it's retried next launch if offline.
                        repairs.push(id);
                        continue;
                    }
                    // An automatic cover is looked up again. One you added from a
                    // file can't be fetched, so the item shows no cover until you
                    // add one; lookups still leave it alone.
                    item.cover = None;
                    item.cover_checked_at = None;
                    if !item.cover_locked {
                        repairs.push(id);
                    }
                    if let Some(db) = &self.db
                        && let Err(error) = db.set_cover(id, None, item.cover_locked, None)
                    {
                        failure = Some(format!("Couldn't save the cover: {error}"));
                    }
                }
            }
            CoverEvent::Choices { .. } | CoverEvent::Loaded { .. } => {}
        }
        for file in unused_files {
            self.forget_cover(&file);
        }
        self.repair_covers(&repairs);
        if let Some((id, details)) = found_details {
            self.use_details(id, &details);
        }
        if let Some(error) = failure {
            self.notify_error(error);
        } else if let Some(text) = message {
            self.notify(text);
        }
    }

    /// Fills in what's blank from the match a cover came from (a film's
    /// director, a game's developer, a book's page count), and links a show
    /// to its TVmaze entry for the episode guide. Nothing you entered is replaced.
    fn use_details(&mut self, id: i64, details: &Details) {
        let Some(item) = self.items.iter_mut().find(|item| item.id == Some(id)) else {
            return;
        };
        let mut changed = false;
        if item.creator.trim().is_empty()
            && let Some(creator) = &details.creator
        {
            item.creator = creator.clone();
            changed = true;
        }
        if item.year.is_none() && details.year.is_some() {
            item.year = details.year;
            changed = true;
        }
        if item.kind == MediaKind::Book && item.progress_total.is_none() && details.total.is_some()
        {
            item.progress_total = details.total;
            changed = true;
        }
        let item = item.clone();
        if changed {
            if let Some(db) = &self.db
                && let Err(error) = db.save_details(&item)
            {
                self.notify_error(format!("Couldn't save the details: {error}"));
            }
            if let Some(editor) = self.editor.as_mut()
                && editor.item_id() == Some(id)
            {
                editor.fill_blanks(&item);
            }
            self.refilter();
        }
        if item.kind == MediaKind::Show
            && details.source == covers::Source::TvMaze
            && let Ok(show) = details.key.parse::<u64>()
        {
            self.link_show(id, show);
        }
    }

    /// Remembers which TVmaze show an item is, and fetches its episode guide.
    fn link_show(&mut self, id: i64, show: u64) {
        let ext_id = show.to_string();
        let known = self.links.iter().any(|link| {
            link.source == Source::Tvmaze && link.item_id == Some(id) && link.ext_id == ext_id
        });
        if !known {
            let Some(db) = &self.db else {
                return;
            };
            if let Err(error) = db.link_item(Source::Tvmaze, &ext_id, id, &Fields::default()) {
                self.notify_error(format!("Couldn't save the show's link: {error}"));
                return;
            }
            if let Ok(links) = db.links() {
                self.links = links;
            }
            self.guides.remove(&id);
            self.guides_asked.remove(&id);
        }
        self.fetch_guide(id, false);
    }

    /// The TVmaze show an item is linked to.
    fn show_of(&self, id: i64) -> Option<u64> {
        self.links
            .iter()
            .find(|link| link.source == Source::Tvmaze && link.item_id == Some(id))
            .and_then(|link| link.ext_id.parse().ok())
    }

    /// Asks for a show's episode guide once per session.
    fn fetch_guide(&mut self, id: i64, user: bool) {
        if self.prefs.offline || self.guides.contains_key(&id) || self.guides_asked.contains(&id) {
            return;
        }
        let Some(show) = self.show_of(id) else {
            return;
        };
        if let Some(art) = self.art.as_mut() {
            self.guides_asked.insert(id);
            art.fetch_episodes(id, show, user);
        }
    }

    /// Shows whose covers came before episode guides did aren't linked to
    /// TVmaze. Looking each up once, keeping its cover, links it.
    fn link_older_shows(&mut self) {
        if self.prefs.shows_linked || self.db.is_none() {
            return;
        }
        self.prefs.shows_linked = true;
        let ids: Vec<i64> = self
            .items
            .iter()
            .filter(|item| {
                item.kind == MediaKind::Show
                    && item.status != Status::Dropped
                    && item.cover.is_some()
            })
            .filter_map(|item| item.id)
            .filter(|&id| self.show_of(id).is_none())
            .collect();
        for id in ids {
            self.link_to_guide(id);
        }
    }

    /// Looks a show up on TVmaze, keeping its cover, so a match links it
    /// to its episode guide. Once a session for each show.
    fn link_to_guide(&mut self, id: i64) {
        if self.prefs.offline || !self.shows_looked_up.insert(id) {
            return;
        }
        let Some(item) = self.items.iter().find(|item| item.id == Some(id)) else {
            return;
        };
        if let Some(art) = self.art.as_mut()
            && !art.is_busy(id)
        {
            art.find(item, false, false);
        }
    }

    /// Episode guides for the shows you're watching or have watched, in the background.
    fn fetch_guides(&mut self) {
        let shows: Vec<i64> = self
            .items
            .iter()
            .filter(|item| item.kind == MediaKind::Show && item.status != Status::Dropped)
            .filter_map(|item| item.id)
            .collect();
        for id in shows {
            self.fetch_guide(id, false);
        }
    }

    /// Keeps a show's episode count in step with what's aired, unless you've
    /// set your own count since the last time.
    fn use_guide(&mut self, id: i64, show: u64, guide: Guide) {
        let aired = guide.aired(self.today);
        let ext_id = show.to_string();
        if aired > 0
            && let Some(link) = self.links.iter_mut().find(|link| {
                link.source == Source::Tvmaze && link.item_id == Some(id) && link.ext_id == ext_id
            })
            && let Some(item) = self.items.iter_mut().find(|item| item.id == Some(id))
        {
            let ours = item.progress_total;
            let yours = ours.is_some() && ours != link.snapshot.progress_total;
            // Never a total below what you've watched: the guide is probably
            // for another show of the same name.
            let fits = item.progress.unwrap_or(0) <= aired;
            if fits && !yours && ours != Some(aired) {
                item.progress_total = Some(aired);
                let item = item.clone();
                if let Some(db) = &self.db {
                    let _ = db.save_details(&item);
                }
                if let Some(editor) = self.editor.as_mut()
                    && editor.item_id() == Some(id)
                {
                    editor.fill_blanks(&item);
                }
            }
            if link.snapshot.progress_total != Some(aired) {
                link.snapshot.progress_total = Some(aired);
                if let Some(db) = &self.db {
                    let _ = db.link_item(Source::Tvmaze, &ext_id, id, &link.snapshot);
                }
            }
        }
        self.guides.insert(id, guide);
    }

    /// Fetches covers again for items whose cover file couldn't be read.
    fn repair_covers(&mut self, ids: &[i64]) {
        if self.prefs.offline {
            return;
        }
        let lookups_on = self.prefs.find_covers;
        let Some(art) = self.art.as_mut() else {
            return;
        };
        for item in self
            .items
            .iter()
            .filter(|item| item.id.is_some_and(|id| ids.contains(&id)))
        {
            let id = item.id.expect("filtered on id");
            if !art.first_repair(id) {
                continue;
            }
            match &item.cover {
                Some(cover) if item.cover_locked => {
                    if let Some(url) = &cover.url {
                        art.use_url(id, url.clone(), &cover.source, false, None);
                    }
                }
                None if lookups_on && !art.is_busy(id) => art.find(item, false, false),
                _ => {}
            }
        }
    }

    fn forget_cover(&mut self, file: &str) {
        if let Some(art) = self.art.as_mut() {
            art.forget(file);
        }
    }

    /// What the editor needs to show the cover of the item it's editing.
    /// The episode guide's line and the item's pages on other sites, for the editor.
    fn extras(&mut self) -> Extras {
        let Some(editor) = &self.editor else {
            return Extras::default();
        };
        let Some(id) = editor.item_id() else {
            return Extras::default();
        };
        let (kind, status) = (editor.draft.kind, editor.draft.status);
        let watched = editor.draft.progress.trim().parse().unwrap_or(0);
        let mut pages: Vec<(&'static str, String)> = self
            .links
            .iter()
            .filter(|link| link.item_id == Some(id))
            .filter_map(|link| Some((link.source.name(), link.page()?)))
            .collect();
        pages.sort();
        let episodes = if kind == MediaKind::Show {
            // Opening a show fetches its guide if it hasn't come yet, or
            // looks the show up to link it to one.
            if self.show_of(id).is_some() {
                self.fetch_guide(id, true);
            } else if self.prefs.find_covers {
                self.link_to_guide(id);
            }
            self.guides
                .get(&id)
                .and_then(|guide| guide.note(watched, status, self.today))
        } else {
            None
        };
        Extras { episodes, pages }
    }

    fn cover_view(&mut self) -> CoverView {
        let Some(editor) = &self.editor else {
            return CoverView::default();
        };
        let id = editor.item_id();
        let automatic = self.prefs.find_covers && !self.prefs.offline;
        let offline = self.prefs.offline;
        let item = id.and_then(|id| self.items.iter().find(|item| item.id == Some(id)));
        let Some(art) = self.art.as_mut() else {
            return CoverView {
                saved: id.is_some(),
                automatic,
                offline,
                ..CoverView::default()
            };
        };
        let picker = match &art.picker {
            Some(picker) if Some(picker.item_id()) != id => PickerView::Closed,
            Some(Picker::Loading { .. }) => PickerView::Loading,
            Some(Picker::Ready { choices, .. }) => PickerView::Ready(
                choices
                    .iter()
                    .map(|choice| {
                        (
                            choice.label.clone(),
                            choice.source.name(),
                            choice.texture.clone(),
                        )
                    })
                    .collect(),
            ),
            None => PickerView::Closed,
        };
        CoverView {
            texture: item.and_then(|item| art.texture(item)),
            light: item.and_then(|item| art.light(item)),
            source: item.and_then(|item| item.cover.as_ref().map(|cover| cover.source.clone())),
            busy: id.is_some_and(|id| art.is_busy(id)),
            saved: id.is_some(),
            removed: item.is_some_and(|item| item.cover.is_none() && item.cover_locked),
            automatic,
            offline,
            picker,
        }
    }

    fn find_cover_again(&mut self, id: Option<i64>) {
        let Some(id) = id else {
            return;
        };
        let Some(item) = self.items.iter_mut().find(|item| item.id == Some(id)) else {
            return;
        };
        // Asking again hands the cover back to automatic lookups.
        item.cover_locked = false;
        if let Some(db) = &self.db {
            let _ = db.set_cover(id, item.cover.as_ref(), false, item.cover_checked_at);
        }
        let item = item.clone();
        if let Some(art) = self.art.as_mut() {
            art.find(&item, true, true);
        }
    }

    fn open_cover_picker(&mut self, id: Option<i64>) {
        let Some(item) = self.item(id).cloned() else {
            return;
        };
        if let Some(art) = self.art.as_mut() {
            art.open_picker(&item);
        }
    }

    fn pick_cover(&mut self, id: Option<i64>, index: usize) {
        let (Some(id), Some(art)) = (id, self.art.as_mut()) else {
            return;
        };
        let Some(Picker::Ready { choices, .. }) = &art.picker else {
            return;
        };
        let Some(choice) = choices.get(index) else {
            return;
        };
        let (url, source) = (choice.url.clone(), choice.source.name());
        let details = choice.details.clone();
        art.picker = None;
        art.use_url(id, url, source, true, Some(details));
    }

    fn use_cover_link(&mut self, id: Option<i64>, link: String) {
        let (Some(id), Some(art)) = (id, self.art.as_mut()) else {
            return;
        };
        let link = link.trim();
        if !is_secure(link) {
            self.notify_error("Paste a web address that starts with https://");
            return;
        }
        art.use_url(id, link.to_owned(), "Image link", true, None);
        if let Some(editor) = self.editor.as_mut() {
            editor.clear_link();
        }
    }

    fn remove_cover(&mut self, id: Option<i64>) {
        let Some(id) = id else {
            return;
        };
        let Some(item) = self.items.iter_mut().find(|item| item.id == Some(id)) else {
            return;
        };
        let removed = item.cover.take();
        // Locked, so the next automatic lookup doesn't put it straight back.
        item.cover_locked = true;
        if let Some(db) = &self.db {
            let _ = db.set_cover(id, None, true, item.cover_checked_at);
        }
        if let Some(cover) = removed {
            self.forget_cover(&cover.file);
        }
    }

    /// A Goodreads or Letterboxd export dropped on the window is imported; an
    /// image becomes the open item's cover.
    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        });
        let (exports, others): (Vec<PathBuf>, Vec<PathBuf>) = dropped
            .into_iter()
            .partition(|path| files::could_be_export(path));
        if !exports.is_empty() {
            self.read_export(&exports);
            return;
        }
        let Some(path) = others.into_iter().next() else {
            return;
        };
        if self.import.is_some() {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            self.import_error(format!("“{name}” isn't a Goodreads or Letterboxd export."));
            return;
        }
        let id = self.editor.as_ref().and_then(Editor::item_id);
        match (id, self.art.as_mut()) {
            (Some(id), Some(art)) => art.use_file(id, path),
            _ => self.notify(
                "Open a saved item, then drop an image on the window to make it the cover.",
            ),
        }
    }

    /// Dims the window while a file is dragged over it.
    fn drop_hint(&self, ctx: &egui::Context) {
        if ctx.input(|input| input.raw.hovered_files.is_empty()) {
            return;
        }
        let painter = ctx.layer_painter(LayerId::new(
            Order::Foreground,
            egui::Id::unique("drop_hint"),
        ));
        let screen = ctx.content_rect();
        painter.rect_filled(screen, 0, theme::faded(theme::NIGHT, 0.9));
        painter.rect_stroke(
            screen.shrink(24.0),
            CornerRadius::same(18),
            Stroke::new(1.5, theme::faded(GILT, 0.6)),
            StrokeKind::Inside,
        );
        let export = ctx.input(|input| {
            input
                .raw
                .hovered_files
                .iter()
                .any(|file| file.path.as_deref().is_some_and(files::could_be_export))
        });
        let text = if export || self.import.is_some() {
            "Drop your Goodreads or Letterboxd export to import it"
        } else if self.editor.as_ref().and_then(Editor::item_id).is_some() {
            "Drop the image to make it the cover"
        } else {
            "Open a saved item first to drop a cover on it"
        };
        painter.text(
            screen.center() - vec2(0.0, 28.0),
            Align2::CENTER_CENTER,
            icon::UPLOAD,
            theme::body(40.0),
            GILT,
        );
        painter.text(
            screen.center() + vec2(0.0, 18.0),
            Align2::CENTER_CENTER,
            text,
            theme::serif(22.0),
            PAPER,
        );
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() || self.load_error.is_some() || self.import.is_some() {
            return;
        }
        let pressed = |key: Key| {
            ctx.input_mut(|input| {
                input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, key))
            })
        };
        if pressed(Key::N) {
            self.request(Next::New(self.new_item_kind()));
        }
        if pressed(Key::F) {
            self.focus_search = true;
        }
        if self.editor.is_some() {
            if pressed(Key::S) || pressed(Key::Enter) {
                self.save_editor();
                return;
            }
            if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                self.request(Next::Close);
                return;
            }
        }
        // Delete works whether or not the editor is open, as long as you're not typing.
        if let Some(id) = self.selected
            && !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Delete))
        {
            self.confirm = Some(Confirm::Delete(id));
        }
        // The arrow keys move through the list, and Enter opens the selected
        // item, when no field or button has the keyboard.
        let keyboard_free = !ctx.egui_wants_keyboard_input()
            && ctx.memory(|memory| memory.focused().is_none())
            && !egui::Popup::is_any_open(ctx);
        if keyboard_free && self.prefs.view == ViewMode::Backlog {
            let alt = |key| ctx.input_mut(|input| input.consume_key(Modifiers::ALT, key));
            if alt(Key::ArrowDown) {
                self.nudge_plan(1);
            } else if alt(Key::ArrowUp) {
                self.nudge_plan(-1);
            }
        }
        if keyboard_free {
            let pressed = |keys: [Key; 2]| {
                ctx.input_mut(|input| {
                    keys.iter()
                        .any(|&key| input.consume_key(Modifiers::NONE, key))
                })
            };
            if pressed([Key::ArrowDown, Key::ArrowRight]) {
                self.move_selection(1);
            } else if pressed([Key::ArrowUp, Key::ArrowLeft]) {
                self.move_selection(-1);
            }
            if self.editor.is_none()
                && let Some(id) = self.selected
                && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
            {
                self.request(Next::Open(id));
            }
        }
    }

    // ----- Layout -----

    /// The top of the window: the name, the kinds and the main actions, then
    /// search, filters and the view switch.
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new(icon::LIBRARY)
                    .font(theme::body(22.0))
                    .color(GILT),
            );
            ui.label(
                RichText::new(APP_NAME)
                    .font(theme::serif(19.0))
                    .color(PAPER),
            );
            ui.add_space(20.0);

            if !self.prefs.sidebar {
                let count =
                    |kind: MediaKind| self.items.iter().filter(|item| item.kind == kind).count();
                let mut segments = vec![Segment::new(None, "All").count(self.items.len())];
                for kind in MediaKind::ALL {
                    segments.push(
                        Segment::new(Some(kind), kind.plural())
                            .icon(theme::kind_icon(kind))
                            .count(count(kind)),
                    );
                }
                let mut kind = self.prefs.filter.kind;
                if theme::segmented(ui, &mut kind, &segments) {
                    self.prefs.filter.kind = kind;
                    self.refilter();
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = theme::ghost_button(RichText::new(icon::MORE).font(theme::body(20.0)))
                    .min_size(vec2(34.0, 32.0));
                let (menu, _) = MenuButton::from_button(more).ui(ui, |ui| self.main_menu(ui));
                // A gilt dot until you've seen a new version offered in the menu.
                if let Some(release) = self.available_update()
                    && self.prefs.updates.seen.as_deref() != Some(release.tag.as_str())
                {
                    ui.painter()
                        .circle_filled(menu.rect.right_top() + vec2(-7.0, 7.0), 3.5, GILT);
                }
                ui.add_space(2.0);
                ui.add_enabled_ui(self.db.is_some(), |ui| {
                    let add = theme::primary_button(ui, &format!("{}  Add", icon::PLUS));
                    if add.on_hover_text("Add an item (Ctrl+N)").clicked() {
                        self.request(Next::New(self.new_item_kind()));
                    }
                });
            });
        });
        ui.add_space(10.0);
        self.filter_bar(ui);
    }

    fn main_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(260.0);
        let item = |glyph: &str, label: &str| Button::new(format!("{glyph}   {label}"));
        if let Some(release) = self.available_update().cloned()
            && let Some(repository) = updates::repository()
        {
            self.prefs.updates.seen = Some(release.tag.clone());
            let label = format!(
                "{}   Get version {}",
                icon::ARROW_CIRCLE_UP,
                release.version()
            );
            if ui
                .add(Button::new(RichText::new(label).color(GILT)))
                .on_hover_text("Opens the release page, with the installer and what's changed")
                .clicked()
            {
                links::open(ui.ctx(), &release.page(&repository));
                ui.close();
            }
            ui.separator();
        }
        for (source, label) in [
            (Source::Goodreads, "Import from Goodreads..."),
            (Source::Letterboxd, "Import from Letterboxd..."),
            (Source::Steam, "Sync with Steam..."),
        ] {
            let online = source != Source::Steam || !self.prefs.offline;
            if ui
                .add_enabled(
                    self.db.is_some() && online,
                    item(theme::kind_icon(source.kind()), label),
                )
                .clicked()
            {
                self.open_import(source);
                ui.close();
            }
        }
        ui.separator();
        if ui
            .add_enabled(
                !self.items.is_empty(),
                item(icon::EXPORT, "Export library to CSV"),
            )
            .clicked()
        {
            self.export_csv();
            ui.close();
        }
        if ui.add(item(icon::FOLDER, "Show library file")).clicked() {
            self.reveal_library();
            ui.close();
        }
        let backups = platform::backups_dir(&self.db_path);
        if ui
            .add_enabled(backups.is_dir(), item(icon::ARCHIVE, "Show backups"))
            .on_hover_text("A copy of your library from each of the last 14 days you used it")
            .clicked()
        {
            self.reveal_backups();
            ui.close();
        }
        ui.checkbox(&mut self.prefs.sidebar, "Show sidebar");
        ui.separator();
        let mut offline = self.prefs.offline;
        if ui
            .checkbox(&mut offline, "Stay offline")
            .on_hover_text(OFFLINE)
            .changed()
        {
            self.set_offline(offline, &ui.ctx().clone());
        }
        ui.add_enabled_ui(!self.prefs.offline, |ui| self.online_menu(ui));
        ui.separator();
        let small = |text: String| RichText::new(text).font(theme::body(12.0)).color(FADED);
        ui.label(small(format!("{APP_NAME} {}", updates::CURRENT)));
        ui.label(small(
            "Covers from Open Library, Apple, TVmaze and Steam".to_owned(),
        ));
    }

    /// The menu's settings for what the app does over the internet.
    fn online_menu(&mut self, ui: &mut Ui) {
        let was_on = self.prefs.find_covers;
        ui.checkbox(&mut self.prefs.find_covers, "Find covers online")
            .on_hover_text(COVER_SOURCES);
        if self.prefs.find_covers && !was_on {
            self.queue_missing_covers(false);
        }
        if updates::repository().is_some() {
            let was_on = self.prefs.updates.check;
            ui.checkbox(&mut self.prefs.updates.check, "Check for updates")
                .on_hover_text(
                    "Once a day, asks GitHub whether there's a newer version. Nothing about \
                     you or your library is sent.",
                );
            if self.prefs.updates.check && !was_on {
                self.check_for_updates(&ui.ctx().clone());
            }
        }
        let find = Button::new(format!("{}   Find missing covers now", icon::REFRESH));
        if ui
            .add_enabled(self.art.is_some(), find)
            .on_hover_text("Tries again for every item without a cover")
            .clicked()
        {
            self.queue_missing_covers(true);
            ui.close();
        }
    }

    fn filter_bar(&mut self, ui: &mut Ui) {
        let before = self.prefs.filter.clone();
        let mut view_changed = false;
        // A narrow window (half the screen, say) loses the words that go with
        // icons and menus first, then some of the search box.
        let room = ui.available_width();
        let words = room >= 910.0;
        let everything_else = if words { 760.0 } else { 580.0 };
        let search_width = (room - everything_else).clamp(150.0, 300.0);
        ui.horizontal(|ui| {
            let filter = &mut self.prefs.filter;
            let search = ui.add(
                TextEdit::singleline(&mut filter.search)
                    .hint_text(if words {
                        "Search titles, people, tags and notes"
                    } else {
                        "Search"
                    })
                    .desired_width(search_width)
                    .margin(Margin {
                        left: 32,
                        right: 10,
                        top: 6,
                        bottom: 6,
                    }),
            );
            let glass = if search.has_focus() { GILT } else { FADED };
            ui.painter().text(
                pos2(search.rect.left() + 17.0, search.rect.center().y),
                Align2::CENTER_CENTER,
                icon::SEARCH,
                theme::body(15.0),
                glass,
            );
            if std::mem::take(&mut self.focus_search) {
                search.request_focus();
            }
            if !filter.search.is_empty()
                && theme::icon_button(ui, icon::CLOSE, "Clear search").clicked()
            {
                filter.search.clear();
            }

            let in_backlog = self.prefs.view == ViewMode::Backlog;
            let in_stats = self.prefs.view == ViewMode::Stats;
            if !self.prefs.sidebar && !in_backlog && !in_stats {
                if words {
                    ui.add_space(12.0);
                    ui.label(RichText::new("Status").color(FADED));
                }
                egui::ComboBox::from_id_salt("status_filter")
                    .width(126.0)
                    .selected_text(
                        filter
                            .status
                            .map_or(if words { "Any" } else { "Any status" }, Status::label),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut filter.status, None, "Any");
                        for status in Status::ALL {
                            ui.selectable_value(&mut filter.status, Some(status), status.label());
                        }
                    });
            }

            if !in_backlog && !in_stats {
                if words {
                    ui.add_space(12.0);
                    ui.label(RichText::new("Sort").color(FADED));
                }
                let mut sort = filter.sort;
                egui::ComboBox::from_id_salt("sort")
                    .width(152.0)
                    .selected_text(sort.label())
                    .show_ui(ui, |ui| {
                        for key in SortKey::ALL {
                            ui.selectable_value(&mut sort, key, key.label());
                        }
                    });
                if sort != filter.sort {
                    filter.sort_by(sort);
                }
                let (glyph, tooltip) = if filter.descending {
                    (icon::SORT_DOWN, "Highest first. Click to reverse.")
                } else {
                    (icon::SORT_UP, "Lowest first. Click to reverse.")
                };
                if theme::icon_button(ui, glyph, tooltip).clicked() {
                    filter.descending = !filter.descending;
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Right to left, so these are listed last to first.
                let views = [
                    Segment::new(ViewMode::Stats, if words { "Stats" } else { "" })
                        .icon(icon::CHART)
                        .tooltip("What you finished, year by year"),
                    Segment::new(ViewMode::Backlog, if words { "Backlog" } else { "" })
                        .icon(icon::BACKLOG)
                        .tooltip("What you plan to get to, in your order"),
                    Segment::new(ViewMode::Posters, "")
                        .icon(icon::POSTERS)
                        .tooltip("Posters"),
                    Segment::new(ViewMode::Cards, "")
                        .icon(icon::CARDS)
                        .tooltip("Cards"),
                    Segment::new(ViewMode::Table, "")
                        .icon(icon::TABLE)
                        .tooltip("Table"),
                ];
                view_changed = theme::segmented(ui, &mut self.prefs.view, &views);
                ui.add_space(8.0);
                let count = if in_backlog {
                    format!("{} planned", self.visible.len())
                } else if in_stats {
                    String::new()
                } else {
                    format!("{} shown", self.visible.len())
                };
                if ui.available_width() > 80.0 {
                    ui.label(RichText::new(count).color(FADED));
                }
            });
        });
        if self.prefs.filter != before || view_changed {
            self.refilter();
        }
    }

    fn status_bar(&self, ui: &mut Ui) {
        let year = self.today.year();
        let in_progress = self
            .items
            .iter()
            .filter(|item| item.status == Status::InProgress)
            .count();
        let finished_this_year = self
            .items
            .iter()
            .filter(|item| item.status == Status::Finished)
            .filter(|item| item.finished_on.is_some_and(|date| date.year() == year))
            .count();
        let small = |text: String, color| RichText::new(text).font(theme::body(12.5)).color(color);
        ui.horizontal(|ui| {
            ui.label(small(
                format!(
                    "{}, {in_progress} in progress, {finished_this_year} finished in {year}",
                    plural(self.items.len(), "item"),
                ),
                FADED,
            ));
            if self.prefs.offline {
                ui.add_space(14.0);
                ui.label(small(
                    format!("{}  Staying offline", icon::OFFLINE),
                    INK_WASH,
                ))
                .on_hover_text(OFFLINE);
            }
            if self.steam_job.is_some() {
                ui.add_space(14.0);
                ui.add(Spinner::new().size(12.0).color(GILT));
                ui.label(small("Syncing with Steam".to_owned(), INK_WASH));
            }
            if let Some(art) = &self.art
                && art.pending() > 0
            {
                ui.add_space(14.0);
                ui.add(Spinner::new().size(12.0).color(GILT));
                ui.label(small(
                    format!("Finding covers, {} to go", art.pending()),
                    INK_WASH,
                ));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(Label::new(small(self.db_path.display().to_string(), FADED)).truncate())
                    .on_hover_text("Your library is saved here as you go");
            });
        });
    }

    fn editor_panel(&mut self, ui: &mut Ui) {
        let today = self.today;
        let cover = self.cover_view();
        let extras = self.extras();
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let id = editor.item_id();
        match editor.ui(ui, today, &cover, &extras) {
            EditorAction::Save => self.save_editor(),
            EditorAction::Close => self.request(Next::Close),
            EditorAction::Delete => {
                if let Some(id) = id {
                    self.confirm = Some(Confirm::Delete(id));
                }
            }
            EditorAction::FindCover => self.find_cover_again(id),
            EditorAction::ChooseCover => self.open_cover_picker(id),
            EditorAction::PickCover(index) => self.pick_cover(id, index),
            EditorAction::ClosePicker => {
                if let Some(art) = self.art.as_mut() {
                    art.picker = None;
                }
            }
            EditorAction::UseLink(link) => self.use_cover_link(id, link),
            EditorAction::RemoveCover => self.remove_cover(id),
            EditorAction::None => {}
        }
    }

    fn central(&mut self, ui: &mut Ui) {
        if let Some(error) = &self.load_error {
            let backup = self.last_backup.as_deref();
            if views::load_error(ui, error, &self.db_path, backup) {
                self.reveal_backups();
            }
            return;
        }
        if self.items.is_empty() {
            match views::empty_library(ui) {
                EmptyAction::Add => self.request(Next::New(MediaKind::Book)),
                EmptyAction::Samples => self.add_samples(),
                EmptyAction::Import(source) => self.open_import(source),
                EmptyAction::None => {}
            }
            return;
        }
        if self.visible.is_empty() {
            if views::no_matches(ui) {
                self.prefs.filter.clear();
                self.refilter();
            }
            return;
        }
        let reveal = self.reveal.take().and_then(|id| {
            self.visible
                .iter()
                .position(|&index| self.items[index].id == Some(id))
        });
        let art = self.art.as_mut();
        let (items, visible, selected) = (&self.items, &self.visible, self.selected);
        let action = match self.prefs.view {
            ViewMode::Table => views::table(
                ui,
                items,
                visible,
                selected,
                &self.prefs.filter,
                self.today,
                reveal,
                art,
            ),
            ViewMode::Cards => views::cards(ui, items, visible, selected, reveal, art),
            ViewMode::Posters => views::posters(ui, items, visible, selected, reveal, art),
            ViewMode::Backlog => {
                let kinds: Vec<MediaKind> = match self.prefs.filter.kind {
                    Some(kind) => vec![kind],
                    None => MediaKind::ALL.to_vec(),
                };
                let searching = !self.prefs.filter.search.trim().is_empty();
                views::backlog(ui, items, visible, &kinds, selected, searching, reveal, art)
            }
            ViewMode::Stats => {
                let stats = stats::compute(items, visible, self.prefs.stats_span, self.today);
                stats_view::stats_page(
                    ui,
                    items,
                    &stats,
                    &mut self.prefs.stats_span,
                    self.today,
                    art,
                )
            }
        };
        match action {
            ViewAction::Open(id) => self.request(Next::Open(id)),
            ViewAction::Step(id) => self.quick_change(id, |item, today| item.step_progress(today)),
            ViewAction::FinishAgain(id) => self.quick_change(id, |item, today| {
                let before = item.times_finished();
                item.finish_again(today);
                item.times_finished() > before
            }),
            ViewAction::SetStatus(id, status) => self.quick_change(id, |item, today| {
                item.set_status(status, today);
                true
            }),
            ViewAction::Delete(id) => self.confirm = Some(Confirm::Delete(id)),
            ViewAction::Reorder(kind, ids) => self.reorder_backlog(kind, &ids),
            ViewAction::New(kind) => self.request(Next::New(kind)),
            ViewAction::Sort(key) => {
                self.prefs.filter.sort_by(key);
                self.refilter();
                ui.ctx().request_repaint();
            }
            ViewAction::None => {}
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.confirm else {
            return;
        };
        let (heading, body, yes, no) = match confirm {
            Confirm::Delete(id) => (
                "Delete this item?",
                format!(
                    "“{}” will be removed from your library. This can't be undone.",
                    self.title_of(id)
                ),
                "Delete",
                "Cancel",
            ),
            Confirm::Discard(_) => (
                "Discard your changes?",
                "Your edits to this item haven't been saved.".to_owned(),
                "Discard",
                "Keep editing",
            ),
        };
        let mut answer = None;
        let frame = Frame::window(&ctx.global_style()).inner_margin(Margin::same(24));
        let modal = egui::Modal::new(egui::Id::unique("confirm_dialog"))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(heading).font(theme::serif(21.0)).color(PAPER));
                ui.add_space(6.0);
                ui.label(RichText::new(body).color(theme::TEXT));
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    if theme::danger_button(ui, yes).clicked() {
                        answer = Some(true);
                    }
                    if ui.button(no).clicked() {
                        answer = Some(false);
                    }
                });
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(false);
        }
        match answer {
            Some(true) => {
                self.confirm = None;
                match confirm {
                    Confirm::Delete(id) => self.delete(id),
                    Confirm::Discard(next) => {
                        self.editor = None;
                        self.go(next);
                    }
                }
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        let Some(toast) = self.toast.as_mut() else {
            return;
        };
        let lifetime = if toast.undo {
            15.0
        } else if toast.reveal.is_some() || toast.link.is_some() {
            10.0
        } else {
            4.0
        };
        let expires_at = *toast.expires_at.get_or_insert(now + lifetime);
        if now >= expires_at {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_secs_f64(expires_at - now));

        let mut reveal = None;
        let mut dismiss = false;
        let mut undo = false;
        let mut open_link = None;
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -42.0))
            .show(ctx, |ui| {
                Frame::popup(ui.style())
                    .inner_margin(Margin {
                        left: 14,
                        right: 6,
                        top: 6,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        ui.set_max_width(460.0);
                        ui.horizontal(|ui| {
                            let (glyph, color) = if toast.is_error {
                                (icon::WARNING, theme::ROSE)
                            } else {
                                (toast.icon.unwrap_or(icon::CHECK), GILT)
                            };
                            ui.label(RichText::new(glyph).font(theme::body(16.0)).color(color));
                            ui.label(RichText::new(&toast.text).color(PAPER));
                            if let Some(path) = &toast.reveal
                                && ui
                                    .add(theme::ghost_button(
                                        RichText::new("Show in folder").color(GILT),
                                    ))
                                    .clicked()
                            {
                                reveal = Some(path.clone());
                            }
                            if toast.undo
                                && ui
                                    .add(theme::ghost_button(RichText::new("Undo").color(GILT)))
                                    .on_hover_text("Puts your library back as it was before")
                                    .clicked()
                            {
                                undo = true;
                            }
                            if let Some((label, url)) = &toast.link
                                && ui
                                    .add(theme::ghost_button(RichText::new(label).color(GILT)))
                                    .clicked()
                            {
                                open_link = Some(url.clone());
                            }
                            dismiss = theme::icon_button(ui, icon::CLOSE, "Dismiss").clicked();
                        });
                    });
            });
        if undo {
            self.toast = None;
            self.undo_import();
        } else if let Some(url) = open_link {
            self.toast = None;
            links::open(ctx, &url);
        } else if let Some(path) = reveal
            && let Err(error) = platform::reveal(&path)
        {
            self.notify_error(format!("Couldn't open the folder: {error}"));
        } else if dismiss {
            self.toast = None;
        }
    }
}

impl eframe::App for TrackerApp {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.today = platform::today();
        let ctx = ui.ctx().clone();
        self.now = ctx.input(|input| input.time);
        self.poll_steam();
        self.poll_update_check();
        self.handle_cover_events(&ctx);
        self.handle_dropped_files(&ctx);
        self.handle_shortcuts(&ctx);

        egui::Panel::top("header")
            .frame(Frame::new().fill(theme::BOARD).inner_margin(Margin {
                left: 18,
                right: 14,
                top: 12,
                bottom: 12,
            }))
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("status")
            .frame(
                Frame::new()
                    .fill(theme::NIGHT)
                    .inner_margin(Margin::symmetric(18, 6)),
            )
            .show(ui, |ui| self.status_bar(ui));
        if self.prefs.sidebar {
            egui::Panel::left("sidebar")
                .resizable(false)
                .exact_size(228.0)
                .frame(
                    Frame::new()
                        .fill(theme::BOARD)
                        .inner_margin(Margin::symmetric(10, 16)),
                )
                .show(ui, |ui| {
                    let before = self.prefs.filter.clone();
                    egui::ScrollArea::vertical()
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            views::sidebar(ui, &self.items, &mut self.prefs.filter, self.today);
                        });
                    if self.prefs.filter != before {
                        self.refilter();
                    }
                });
        }
        if self.editor.is_some() {
            egui::Panel::right("editor")
                .default_size(404.0)
                .size_range(360.0..=580.0)
                .frame(
                    Frame::new()
                        .fill(theme::BOARD)
                        .inner_margin(Margin::symmetric(18, 10)),
                )
                .show(ui, |ui| self.editor_panel(ui));
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::NIGHT).inner_margin(Margin {
                left: 18,
                right: 12,
                top: 12,
                bottom: 4,
            }))
            .show(ui, |ui| self.central(ui));

        self.confirm_dialog(&ctx);
        self.import_dialog(&ctx);
        self.show_toast(&ctx);
        self.drop_hint(&ctx);
        if std::mem::take(&mut self.save_now)
            && let Some(storage) = frame.storage_mut()
        {
            eframe::App::save(self, storage);
            storage.flush();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.prefs);
    }
}

/// Debug builds can send Steam requests to a local test server instead.
fn steam_api() -> String {
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("SOLANDER_STEAM_SERVER") {
        return base;
    }
    steam::API.to_owned()
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}
