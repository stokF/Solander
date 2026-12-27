//! The window's side of covers: textures for display, the cover picker,
//! and which items are waiting on a lookup. The lookups themselves run on
//! [`crate::covers::worker`] threads.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use eframe::egui::{self, Color32, TextureFilter, TextureHandle, TextureOptions};

use crate::{
    covers::{
        CoverEvent, CoverWorker, Details, Endpoints, Hint, Job, Query, Source, http::HttpClient,
        imaging,
    },
    model::Item,
    theme,
};

/// Where covers are kept and where to look them up.
pub struct CoverSetup {
    pub dir: PathBuf,
    pub endpoints: Endpoints,
}

enum Slot {
    Loading,
    Ready(Art),
    /// The file was rewritten (the same link or file used again): keep showing
    /// the old picture until the new one has loaded.
    Refreshing(Art),
    Missing,
}

/// A loaded cover and the colour of light it casts.
#[derive(Clone)]
struct Art {
    texture: TextureHandle,
    light: Color32,
}

pub struct PickerChoice {
    pub label: String,
    pub source: Source,
    pub url: String,
    pub texture: TextureHandle,
    pub details: Details,
}

pub enum Picker {
    Loading { id: i64 },
    Ready { id: i64, choices: Vec<PickerChoice> },
}

impl Picker {
    pub fn item_id(&self) -> i64 {
        match self {
            Self::Loading { id } | Self::Ready { id, .. } => *id,
        }
    }
}

pub struct CoverArt {
    worker: CoverWorker,
    dir: PathBuf,
    textures: HashMap<String, Slot>,
    busy: HashSet<i64>,
    /// Items whose unreadable cover was fetched again this session. Once is
    /// enough: a second failure waits for the next launch instead of looping.
    repaired: HashSet<i64>,
    /// ISBNs and Steam app ids from imports, by item.
    hints: HashMap<i64, Hint>,
    pub picker: Option<Picker>,
}

impl CoverArt {
    pub fn new(setup: CoverSetup, http: HttpClient, ctx: &egui::Context) -> Self {
        let wake = ctx.clone();
        let worker = CoverWorker::spawn(
            setup.dir.clone(),
            setup.endpoints,
            Box::new(http),
            move || wake.request_repaint(),
        );
        Self {
            worker,
            dir: setup.dir,
            textures: HashMap::new(),
            busy: HashSet::new(),
            repaired: HashSet::new(),
            hints: HashMap::new(),
            picker: None,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The item's cover, once loaded. Asks for it to be loaded the first time.
    pub fn texture(&mut self, item: &Item) -> Option<TextureHandle> {
        let file = &item.cover.as_ref()?.file;
        match self.textures.get(file) {
            Some(Slot::Ready(art) | Slot::Refreshing(art)) => Some(art.texture.clone()),
            Some(Slot::Loading | Slot::Missing) => None,
            None => {
                self.textures.insert(file.clone(), Slot::Loading);
                self.worker.send(Job::Load { file: file.clone() });
                None
            }
        }
    }

    /// The colour of light an item's loaded cover casts. Doesn't start a load.
    pub fn light(&self, item: &Item) -> Option<Color32> {
        let file = &item.cover.as_ref()?.file;
        match self.textures.get(file)? {
            Slot::Ready(art) | Slot::Refreshing(art) => Some(art.light),
            Slot::Loading | Slot::Missing => None,
        }
    }

    /// Exact ids to look covers up by, from imports.
    pub fn set_hints(&mut self, hints: HashMap<i64, Hint>) {
        self.hints = hints;
    }

    fn query(&self, item: &Item) -> Option<Query> {
        let mut query = Query::from_item(item)?;
        query.hint = self.hints.get(&query.id).cloned();
        Some(query)
    }

    pub fn find(&mut self, item: &Item, replace: bool, user: bool) {
        if let Some(query) = self.query(item) {
            self.busy.insert(query.id);
            self.worker.send(Job::Find {
                query,
                replace,
                user,
            });
        }
    }

    pub fn open_picker(&mut self, item: &Item) {
        if let Some(query) = self.query(item) {
            self.picker = Some(Picker::Loading { id: query.id });
            self.worker.send(Job::Choices { query });
        }
    }

    /// Downloads a specific image. `user` is false for quiet background
    /// repairs; `details` come with a cover picked from the choices.
    pub fn use_url(
        &mut self,
        id: i64,
        url: String,
        source: &str,
        user: bool,
        details: Option<Details>,
    ) {
        self.busy.insert(id);
        self.worker.send(Job::UseUrl {
            id,
            url,
            source: source.to_owned(),
            user,
            details,
        });
    }

    /// Fetches a show's episode guide from TVmaze.
    pub fn fetch_episodes(&mut self, id: i64, show: u64, user: bool) {
        self.worker.send(Job::Episodes { id, show, user });
    }

    pub fn use_file(&mut self, id: i64, path: PathBuf) {
        self.busy.insert(id);
        self.worker.send(Job::UseFile { id, path });
    }

    pub fn is_busy(&self, id: i64) -> bool {
        self.busy.contains(&id)
    }

    /// Lookups still queued or running.
    pub fn pending(&self) -> usize {
        self.worker.pending()
    }

    /// A cover file was just written. If it was already on screen, its name
    /// was reused and the picture may have changed, so load it again.
    fn refresh(&mut self, file: &str) {
        match self.textures.remove(file) {
            Some(Slot::Ready(art) | Slot::Refreshing(art)) => {
                self.textures.insert(file.to_owned(), Slot::Refreshing(art));
                self.worker.send(Job::Load {
                    file: file.to_owned(),
                });
            }
            // Never shown, or failed before: the next draw loads the new file.
            Some(Slot::Loading | Slot::Missing) | None => {}
        }
    }

    /// Deletes a cover file that couldn't be read, and remembers it as missing
    /// so it isn't loaded again until a new copy is written.
    pub fn discard(&mut self, file: &str) {
        self.textures.insert(file.to_owned(), Slot::Missing);
        imaging::remove(&self.dir, file);
    }

    /// True the first time an item's cover is repaired this session.
    pub fn first_repair(&mut self, id: i64) -> bool {
        self.repaired.insert(id)
    }

    /// Deletes a cover file and drops its texture.
    pub fn forget(&mut self, file: &str) {
        self.textures.remove(file);
        imaging::remove(&self.dir, file);
    }

    /// Handles results that only affect display, and returns the ones the app
    /// needs to act on (found, not found, failed, and cover files that couldn't
    /// be read).
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<CoverEvent> {
        let mut for_app = Vec::new();
        for event in self.worker.poll() {
            match event {
                CoverEvent::Loaded { file, image } => {
                    let light = theme::as_light(imaging::signature_color(&image));
                    let texture =
                        ctx.load_texture(format!("cover:{file}"), image, texture_options());
                    self.textures
                        .insert(file, Slot::Ready(Art { texture, light }));
                }
                CoverEvent::LoadFailed { file } => {
                    self.textures.insert(file.clone(), Slot::Missing);
                    for_app.push(CoverEvent::LoadFailed { file });
                }
                CoverEvent::Choices { id, choices } => {
                    if self
                        .picker
                        .as_ref()
                        .is_some_and(|picker| picker.item_id() == id)
                    {
                        let choices = choices
                            .into_iter()
                            .enumerate()
                            .map(|(index, choice)| PickerChoice {
                                texture: ctx.load_texture(
                                    format!("choice:{id}:{index}"),
                                    choice.preview,
                                    texture_options(),
                                ),
                                label: choice.label,
                                source: choice.source,
                                url: choice.url,
                                details: choice.details,
                            })
                            .collect();
                        self.picker = Some(Picker::Ready { id, choices });
                    }
                }
                CoverEvent::Found { id, ref cover, .. } => {
                    self.busy.remove(&id);
                    self.refresh(&cover.file);
                    for_app.push(event);
                }
                CoverEvent::NotFound { id, .. } => {
                    self.busy.remove(&id);
                    for_app.push(event);
                }
                CoverEvent::Guide { .. } => for_app.push(event),
                CoverEvent::Failed { id, .. } => {
                    self.busy.remove(&id);
                    if matches!(self.picker, Some(Picker::Loading { id: waiting }) if waiting == id)
                    {
                        self.picker = None;
                    }
                    for_app.push(event);
                }
            }
        }
        for_app
    }
}

/// Mipmaps keep covers smooth when they're drawn smaller than stored (table thumbnails).
fn texture_options() -> TextureOptions {
    TextureOptions {
        mipmap_mode: Some(TextureFilter::Linear),
        ..TextureOptions::LINEAR
    }
}
