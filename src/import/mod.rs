//! Bringing in your history from Goodreads, Letterboxd and Steam.
//!
//! Each source turns what it has into [`Record`]s. [`merge::plan`] works out
//! what every record means for the library (a new item, changes to one you
//! already have, or nothing) without writing anything, so the app can show
//! what's about to happen before it does.
//!
//! Every imported item keeps a [`Link`] to the record it came from, holding
//! the values that import brought in. Comparing a later import with those
//! tells what changed on the site since (which comes across) apart from what
//! you changed in the app (which stays).

pub mod files;
pub mod goodreads;
pub mod letterboxd;
pub mod merge;
pub mod steam;
pub mod text;

use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

use crate::model::{MediaKind, Status};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    Goodreads,
    Letterboxd,
    Steam,
    /// Not an import: the show a TV item's episode guide comes from, found
    /// along with its cover.
    Tvmaze,
}

impl Source {
    pub const ALL: [Self; 4] = [Self::Goodreads, Self::Letterboxd, Self::Steam, Self::Tvmaze];

    /// Identifier stored in the database. Never change these.
    pub fn key(self) -> &'static str {
        match self {
            Self::Goodreads => "goodreads",
            Self::Letterboxd => "letterboxd",
            Self::Steam => "steam",
            Self::Tvmaze => "tvmaze",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.key() == key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Goodreads => "Goodreads",
            Self::Letterboxd => "Letterboxd",
            Self::Steam => "Steam",
            Self::Tvmaze => "TVmaze",
        }
    }

    /// What this source keeps track of.
    pub fn kind(self) -> MediaKind {
        match self {
            Self::Goodreads => MediaKind::Book,
            Self::Letterboxd => MediaKind::Film,
            Self::Steam => MediaKind::Game,
            Self::Tvmaze => MediaKind::Show,
        }
    }

    /// The record's own page on the site.
    pub fn page(self, ext_id: &str, hint: Option<&str>) -> Option<String> {
        match self {
            Self::Goodreads => ext_id
                .parse::<u64>()
                .ok()
                .map(|id| format!("https://www.goodreads.com/book/show/{id}")),
            // The link itself comes from the export, so only its code is used.
            Self::Letterboxd => hint
                .and_then(|link| link.strip_prefix("boxd.it/"))
                .filter(|code| {
                    (1..=20).contains(&code.len())
                        && code.bytes().all(|byte| byte.is_ascii_alphanumeric())
                })
                .map(|code| format!("https://boxd.it/{code}")),
            Self::Steam => ext_id
                .parse::<u64>()
                .ok()
                .map(|appid| format!("https://store.steampowered.com/app/{appid}")),
            Self::Tvmaze => ext_id
                .parse::<u64>()
                .ok()
                .map(|show| format!("https://www.tvmaze.com/shows/{show}")),
        }
    }
}

/// What a site says about one book, film or game. Also kept with each link
/// as a record of what the last import brought in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fields {
    pub title: String,
    pub creator: String,
    pub year: Option<i32>,
    /// `None` when the site has nothing to say about it.
    pub status: Option<Status>,
    /// In half stars, like the library.
    pub rating: Option<u8>,
    pub progress: Option<u32>,
    pub progress_total: Option<u32>,
    pub platform: String,
    pub tags: Vec<String>,
    pub started_on: Option<Date>,
    pub finished_on: Option<Date>,
    /// Earlier finishes, oldest first: rewatches from a Letterboxd diary.
    pub previous_finishes: Vec<Date>,
    pub notes: String,
}

/// Which Steam games to add. Files add everything they contain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Everything,
    /// Played in the last two weeks.
    Recent,
    /// Played, but not lately.
    Played,
    NeverPlayed,
}

/// One book, film or game from an export or from Steam.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// The site's id for it: a Goodreads book id, a Steam app id, or for
    /// Letterboxd (whose export has no film ids) the title and year.
    pub ext_id: String,
    pub fields: Fields,
    /// The status to give it if it's new, when that isn't `fields.status`.
    pub new_status: Option<Status>,
    /// When it was added there, which becomes a new item's "Added" date.
    pub added_on: Option<Date>,
    /// Place in the site's to-read shelf or watchlist, lower first.
    pub queue_position: Option<u32>,
    /// The ISBN of a Goodreads book, or a Letterboxd film's boxd.it link.
    pub hint: Option<String>,
    pub group: Group,
}

impl Record {
    pub fn new(ext_id: impl Into<String>, fields: Fields) -> Self {
        Self {
            ext_id: ext_id.into(),
            fields,
            new_status: None,
            added_on: None,
            queue_position: None,
            hint: None,
            group: Group::Everything,
        }
    }
}

/// Everything read from one export or one Steam sync.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub source: Source,
    /// The file it came from, or "your Steam library".
    pub origin: String,
    pub records: Vec<Record>,
    /// Rows without a title, which can't be imported.
    pub skipped: usize,
}

/// The link between a library item and the record it was imported from.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub source: Source,
    pub ext_id: String,
    /// `None` once you've deleted the item, so later imports leave it out.
    pub item_id: Option<i64>,
    /// What the last import brought in.
    pub snapshot: Fields,
    pub hint: Option<String>,
    pub synced_at: Timestamp,
}

impl Link {
    /// The record's page on the site, e.g. the book on Goodreads.
    pub fn page(&self) -> Option<String> {
        self.source.page(&self.ext_id, self.hint.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterboxd_links_only_use_the_code_from_the_export() {
        let page = |hint| Source::Letterboxd.page("dune|2021", Some(hint));
        assert_eq!(
            page("boxd.it/lWsC").as_deref(),
            Some("https://boxd.it/lWsC")
        );
        for hint in [
            "",
            "boxd.it/",
            "evil.example/lWsC",
            "boxd.it/../evil",
            "boxd.it/x@evil.example",
            "boxd.it/x\" --utility-cmd-prefix=calc.exe \"",
            "boxd.it/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            assert_eq!(page(hint), None, "{hint:?}");
        }
        assert_eq!(Source::Steam.page("753640/../..", None), None);
    }
}
