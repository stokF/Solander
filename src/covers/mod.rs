//! Finding, downloading and caching cover images.
//!
//! Every source is free and needs no API key:
//!
//! | Kind     | Source                                     |
//! | -------- | ------------------------------------------ |
//! | Books    | Open Library (falls back to Apple Books)   |
//! | Films    | Apple's iTunes Search API                  |
//! | TV shows | TVmaze                                     |
//! | Games    | Steam                                      |
//!
//! Lookups run on a background thread ([`worker`]). Images are resized to
//! 300 x 450 and kept as small JPEGs in a `covers` folder next to the library,
//! so they show offline and never need fetching twice.

pub mod http;
pub mod imaging;
pub mod matching;
pub mod sources;
pub mod worker;

use crate::{
    import::text::one_line,
    model::{Item, MediaKind},
};

pub use sources::{Endpoints, FetchError, Http};
pub use worker::{Choice, CoverEvent, CoverWorker, Details, Job};

/// What's needed to look up one item's cover.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub id: i64,
    pub kind: MediaKind,
    pub title: String,
    pub creator: String,
    pub year: Option<i32>,
    /// An exact id from an import, which beats searching by title.
    pub hint: Option<Hint>,
}

/// Ids that pin down exactly which cover is wanted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hint {
    /// A book's ISBN, from Goodreads.
    Isbn(String),
    /// A game's Steam app id.
    SteamApp(u64),
}

impl Query {
    /// `None` for items that haven't been saved yet.
    pub fn from_item(item: &Item) -> Option<Self> {
        Some(Self {
            id: item.id?,
            kind: item.kind,
            title: item.title.clone(),
            creator: item.creator.clone(),
            year: item.year,
            hint: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    OpenLibrary,
    Apple,
    TvMaze,
    Steam,
}

impl Source {
    /// Shown in the app as "Cover from ...", which also gives the credit TVmaze's licence asks for.
    pub fn name(self) -> &'static str {
        match self {
            Self::OpenLibrary => "Open Library",
            Self::Apple => "Apple",
            Self::TvMaze => "TVmaze",
            Self::Steam => "Steam",
        }
    }
}

/// A possible match from one of the sources.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub source: Source,
    /// The source's own id (Steam app id, TVmaze show id, ...).
    pub key: String,
    pub title: String,
    pub year: Option<i32>,
    /// Authors, directors or developers, when the source says.
    pub creators: Vec<String>,
    /// Image URLs to try in order. The first one that downloads and decodes is used.
    pub image_urls: Vec<String>,
    /// How well this matches the query; see [`matching::score`].
    pub score: f32,
    /// A book's page count, when the source knows it.
    pub total: Option<u32>,
}

impl Candidate {
    /// "Dune · Frank Herbert · 1965", for the cover picker.
    pub fn label(&self) -> String {
        let mut parts = vec![one_line(&self.title)];
        if let Some(creator) = self.creators.first() {
            parts.push(one_line(creator));
        }
        if let Some(year) = self.year {
            parts.push(year.to_string());
        }
        parts.join(" · ")
    }
}
