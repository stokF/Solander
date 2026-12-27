//! What gets tracked: the four kinds of media, their statuses, and a library item.

use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

/// Ratings are stored in half stars: 1 = half a star, 10 = five stars.
pub const MAX_RATING: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MediaKind {
    Book,
    Film,
    Show,
    Game,
}

impl MediaKind {
    pub const ALL: [Self; 4] = [Self::Book, Self::Film, Self::Show, Self::Game];

    /// Identifier stored in the database. Never change these.
    pub fn key(self) -> &'static str {
        match self {
            Self::Book => "book",
            Self::Film => "film",
            Self::Show => "show",
            Self::Game => "game",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Book => "Book",
            Self::Film => "Film",
            Self::Show => "TV show",
            Self::Game => "Game",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            Self::Book => "Books",
            Self::Film => "Films",
            Self::Show => "TV shows",
            Self::Game => "Games",
        }
    }

    /// What the "creator" field means for this kind.
    /// The button for finishing it again: "Read again", "Watched again"...
    pub fn again_label(self) -> &'static str {
        match self {
            Self::Book => "Read again",
            Self::Film | Self::Show => "Watched again",
            Self::Game => "Played again",
        }
    }

    pub fn creator_label(self) -> &'static str {
        match self {
            Self::Book => "Author",
            Self::Film => "Director",
            Self::Show => "Creator",
            Self::Game => "Developer",
        }
    }

    /// What the "platform" field means for this kind.
    pub fn platform_label(self) -> &'static str {
        match self {
            Self::Book => "Format",
            Self::Film => "Watched on",
            Self::Show => "Service",
            Self::Game => "Platform",
        }
    }

    pub fn platform_hint(self) -> &'static str {
        match self {
            Self::Book => "Paperback, Kindle, audiobook...",
            Self::Film => "Cinema, Blu-ray, streaming...",
            Self::Show => "Netflix, Stan, ABC iview...",
            Self::Game => "PC, PS5, Switch...",
        }
    }

    /// The unit progress is counted in, or `None` if this kind doesn't track progress.
    pub fn progress_unit(self) -> Option<&'static str> {
        match self {
            Self::Book => Some("pages"),
            Self::Film => None,
            Self::Show => Some("episodes"),
            Self::Game => Some("hours"),
        }
    }

    /// Whether progress counts towards a known total (pages, episodes)
    /// rather than an open-ended count (hours played).
    pub fn progress_has_total(self) -> bool {
        matches!(self, Self::Book | Self::Show)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Status {
    Planned,
    InProgress,
    Finished,
    OnHold,
    Dropped,
}

impl Status {
    pub const ALL: [Self; 5] = [
        Self::Planned,
        Self::InProgress,
        Self::Finished,
        Self::OnHold,
        Self::Dropped,
    ];

    /// Identifier stored in the database. Never change these.
    pub fn key(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::InProgress => "in_progress",
            Self::Finished => "finished",
            Self::OnHold => "on_hold",
            Self::Dropped => "dropped",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Planned => "Planned",
            Self::InProgress => "In progress",
            Self::Finished => "Finished",
            Self::OnHold => "On hold",
            Self::Dropped => "Dropped",
        }
    }
}

/// How long to wait before looking again for a cover that wasn't found.
pub const COVER_RETRY_DAYS: i64 = 14;

/// A cover image kept in the covers folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    /// File name inside the covers folder, e.g. "12-1a2b3c4d.jpg".
    pub file: String,
    /// Where it came from: "Open Library", "Apple", "TVmaze", "Steam", "Image link" or "Your image".
    pub source: String,
    /// The image's web address, when it came from the web.
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Database row id: `None` until the item has been saved.
    pub id: Option<i64>,
    pub kind: MediaKind,
    pub title: String,
    /// Author, director, creator or developer, depending on the kind.
    pub creator: String,
    pub year: Option<i32>,
    pub status: Status,
    /// In half stars, `1..=MAX_RATING`.
    pub rating: Option<u8>,
    /// Pages read, episodes watched or hours played.
    pub progress: Option<u32>,
    /// Total pages or episodes, when known.
    pub progress_total: Option<u32>,
    /// Format, service or platform, depending on the kind.
    pub platform: String,
    /// Comma-separated.
    pub tags: String,
    pub started_on: Option<Date>,
    pub finished_on: Option<Date>,
    pub notes: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub cover: Option<Cover>,
    /// Set when you picked or removed the cover yourself, so automatic lookups leave it alone.
    pub cover_locked: bool,
    /// When a cover was last looked up automatically, found or not.
    pub cover_checked_at: Option<Timestamp>,
    /// Place in its kind's backlog while planned: lower comes first. The
    /// database keeps this up to date; numbers can have gaps.
    pub backlog_rank: Option<i64>,
    /// Earlier times you finished it (rereads, rewatches, replays), oldest
    /// first. The latest is `finished_on`.
    pub previous_finishes: Vec<Date>,
}

impl Item {
    pub fn new(kind: MediaKind, title: impl Into<String>) -> Self {
        let now = Timestamp::now();
        Self {
            id: None,
            kind,
            title: title.into(),
            creator: String::new(),
            year: None,
            status: Status::Planned,
            rating: None,
            progress: None,
            progress_total: None,
            platform: String::new(),
            tags: String::new(),
            started_on: None,
            finished_on: None,
            notes: String::new(),
            created_at: now,
            updated_at: now,
            cover: None,
            cover_locked: false,
            cover_checked_at: None,
            backlog_rank: None,
            previous_finishes: Vec::new(),
        }
    }

    /// Every day you finished it, oldest first.
    pub fn finishes(&self) -> Vec<Date> {
        let mut days = self.previous_finishes.clone();
        days.extend(self.finished_on);
        days.sort();
        days.dedup();
        days
    }

    /// How many times you've finished it.
    pub fn times_finished(&self) -> usize {
        let latest = usize::from(self.finished_on.is_some() || self.status == Status::Finished);
        self.previous_finishes.len() + latest
    }

    /// Logs finishing it again today: the last finish joins the earlier ones.
    pub fn finish_again(&mut self, today: Date) {
        if let Some(last) = self.finished_on
            && last != today
        {
            self.previous_finishes.push(last);
            tidy_finishes(&mut self.previous_finishes, Some(today));
        }
        self.finished_on = Some(today);
        self.set_status(Status::Finished, today);
    }

    /// Whether to look this item's cover up automatically: it's saved, has no
    /// cover, you haven't removed one, and it hasn't been tried recently.
    pub fn wants_cover_lookup(&self, now: Timestamp) -> bool {
        self.id.is_some()
            && self.cover.is_none()
            && !self.cover_locked
            && self.cover_checked_at.is_none_or(|checked| {
                now.duration_since(checked).as_secs() > COVER_RETRY_DAYS * 86_400
            })
    }

    /// Whether a change affects which cover would be found.
    pub fn cover_query_differs(&self, other: &Item) -> bool {
        self.kind != other.kind
            || self.title.trim() != other.title.trim()
            || self.creator.trim() != other.creator.trim()
            || self.year != other.year
    }

    pub fn tags(&self) -> impl Iterator<Item = &str> {
        self.tags
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
    }

    /// How far through it you are, from 0 to 1, when there's a known total.
    /// Changes status the way the editor does: starting fills in the start
    /// date, and finishing fills in the finish date and completes the progress.
    pub fn set_status(&mut self, status: Status, today: Date) {
        self.status = status;
        match status {
            Status::InProgress => {
                self.started_on.get_or_insert(today);
            }
            Status::Finished => {
                self.finished_on.get_or_insert(today);
                if self.kind.progress_has_total()
                    && let Some(total) = self.progress_total
                {
                    self.progress = Some(total);
                }
            }
            Status::Planned | Status::OnHold | Status::Dropped => {}
        }
    }

    /// What one step of progress is, for kinds where you log one at a time:
    /// an episode watched or an hour played.
    pub fn step_unit(&self) -> Option<&'static str> {
        match self.kind {
            MediaKind::Show => Some("episode"),
            MediaKind::Game => Some("hour"),
            MediaKind::Book | MediaKind::Film => None,
        }
    }

    /// Whether [`Self::step_progress`] would log anything.
    pub fn can_step(&self) -> bool {
        self.step_unit().is_some()
            && !self
                .progress_total
                .is_some_and(|total| self.progress.unwrap_or(0) >= total)
    }

    /// Logs one more episode or hour. Starts the item if it hadn't started,
    /// and finishes it on the last episode. Returns false when there's
    /// nothing to log: films and books, or a show already at its last episode.
    pub fn step_progress(&mut self, today: Date) -> bool {
        if !self.can_step() {
            return false;
        }
        let done = self.progress.unwrap_or(0).saturating_add(1);
        self.progress = Some(done);
        if matches!(
            self.status,
            Status::Planned | Status::OnHold | Status::Dropped
        ) {
            self.set_status(Status::InProgress, today);
        }
        if self.progress_total.is_some_and(|total| done >= total) {
            self.set_status(Status::Finished, today);
        }
        true
    }

    pub fn progress_fraction(&self) -> Option<f32> {
        match (self.progress, self.progress_total) {
            (Some(done), Some(total)) if total > 0 => {
                Some((done as f32 / total as f32).clamp(0.0, 1.0))
            }
            _ => None,
        }
    }

    /// Short description of progress, e.g. "212 / 617 pages" or "31 hours".
    pub fn progress_text(&self) -> Option<String> {
        let unit = self.kind.progress_unit()?;
        let unit_for = |n: u32| {
            if n == 1 {
                unit.trim_end_matches('s')
            } else {
                unit
            }
        };
        match (self.progress, self.progress_total) {
            (Some(done), Some(total)) => Some(format!("{done} of {total} {}", unit_for(total))),
            (Some(done), None) => Some(format!("{done} {}", unit_for(done))),
            (None, Some(total)) => Some(format!("0 of {total} {}", unit_for(total))),
            (None, None) => None,
        }
    }

    pub fn sort_title(&self) -> String {
        sort_key(&self.title)
    }
}

/// Lower-cased title without a leading "The", "A" or "An", so
/// "The Matrix" sorts under M the way it would on a shelf.
pub fn sort_key(title: &str) -> String {
    let lower = title.trim().to_lowercase();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = lower.strip_prefix(article) {
            let rest = rest.trim_start();
            if !rest.is_empty() {
                return rest.to_owned();
            }
        }
    }
    lower
}

/// A half-star rating as a number of stars, e.g. 9 becomes "4.5".
pub fn format_rating(rating: u8) -> String {
    if rating.is_multiple_of(2) {
        format!("{}", rating / 2)
    } else {
        format!("{}.5", rating / 2)
    }
}

/// Earlier finishes kept in order, once each, and apart from the latest.
pub fn tidy_finishes(days: &mut Vec<Date>, latest: Option<Date>) {
    days.sort();
    days.dedup();
    days.retain(|day| Some(*day) != latest);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        for kind in MediaKind::ALL {
            assert_eq!(MediaKind::from_key(kind.key()), Some(kind));
        }
        for status in Status::ALL {
            assert_eq!(Status::from_key(status.key()), Some(status));
        }
        assert_eq!(MediaKind::from_key("podcast"), None);
    }

    #[test]
    fn sort_key_ignores_leading_articles() {
        assert_eq!(sort_key("The Matrix"), "matrix");
        assert_eq!(sort_key("A Scanner Darkly"), "scanner darkly");
        assert_eq!(sort_key("An Unearthly Child"), "unearthly child");
        assert_eq!(sort_key("Theatre of Blood"), "theatre of blood");
        assert_eq!(sort_key("The"), "the");
    }

    #[test]
    fn progress_text_by_kind() {
        let mut book = Item::new(MediaKind::Book, "Dune");
        assert_eq!(book.progress_text(), None);
        book.progress = Some(212);
        book.progress_total = Some(617);
        assert_eq!(book.progress_text().as_deref(), Some("212 of 617 pages"));
        assert!((book.progress_fraction().unwrap() - 212.0 / 617.0).abs() < 1e-6);

        let mut game = Item::new(MediaKind::Game, "Outer Wilds");
        game.progress = Some(1);
        assert_eq!(game.progress_text().as_deref(), Some("1 hour"));
        assert_eq!(game.progress_fraction(), None);

        let mut film = Item::new(MediaKind::Film, "Arrival");
        film.progress = Some(3);
        assert_eq!(film.progress_text(), None);
    }

    #[test]
    fn ratings_format_as_stars() {
        assert_eq!(format_rating(10), "5");
        assert_eq!(format_rating(9), "4.5");
        assert_eq!(format_rating(1), "0.5");
    }

    #[test]
    fn cover_lookups_wait_between_attempts() {
        let now = Timestamp::now();
        let mut item = Item::new(MediaKind::Film, "Arrival");
        assert!(
            !item.wants_cover_lookup(now),
            "unsaved items aren't looked up"
        );
        item.id = Some(1);
        assert!(item.wants_cover_lookup(now));
        item.cover_checked_at = Some(now);
        assert!(!item.wants_cover_lookup(now));
        let later = now
            .checked_add(jiff::SignedDuration::from_hours(
                24 * (COVER_RETRY_DAYS + 1),
            ))
            .unwrap();
        assert!(item.wants_cover_lookup(later));
        item.cover_locked = true;
        assert!(!item.wants_cover_lookup(later));
    }

    #[test]
    fn only_identifying_fields_change_the_cover_query() {
        let item = Item::new(MediaKind::Film, "Arrival");
        let mut edited = item.clone();
        edited.notes = "Great".into();
        edited.rating = Some(9);
        assert!(!item.cover_query_differs(&edited));
        edited.year = Some(2016);
        assert!(item.cover_query_differs(&edited));
    }

    #[test]
    fn tags_are_split_and_trimmed() {
        let mut item = Item::new(MediaKind::Book, "Dune");
        item.tags = " sci-fi,, classic ,".into();
        assert_eq!(item.tags().collect::<Vec<_>>(), ["sci-fi", "classic"]);
    }

    #[test]
    fn logging_an_episode_starts_and_finishes_a_show() {
        let today = jiff::civil::date(2026, 12, 22);
        let mut show = Item::new(MediaKind::Show, "Severance");
        show.progress_total = Some(3);
        assert!(show.step_progress(today));
        assert_eq!(
            (show.progress, show.status, show.started_on),
            (Some(1), Status::InProgress, Some(today))
        );
        assert!(show.step_progress(today));
        assert!(show.step_progress(today));
        assert_eq!(
            (show.progress, show.status, show.finished_on),
            (Some(3), Status::Finished, Some(today))
        );
        assert!(!show.can_step());
        assert!(!show.step_progress(today), "nothing past the last episode");
        assert_eq!(show.progress, Some(3));
    }

    #[test]
    fn hours_have_no_end_and_books_and_films_are_not_stepped() {
        let today = jiff::civil::date(2026, 12, 22);
        let mut game = Item::new(MediaKind::Game, "Hades II");
        game.progress = Some(30);
        game.set_status(Status::OnHold, today);
        assert!(game.step_progress(today));
        assert_eq!((game.progress, game.status), (Some(31), Status::InProgress));
        for kind in [MediaKind::Book, MediaKind::Film] {
            let mut item = Item::new(kind, "Dune");
            assert!(!item.can_step());
            assert!(!item.step_progress(today));
            assert_eq!(item.progress, None);
        }
    }

    #[test]
    fn finishing_completes_known_progress_and_keeps_earlier_dates() {
        let today = jiff::civil::date(2026, 12, 22);
        let earlier = jiff::civil::date(2026, 1, 5);
        let mut book = Item::new(MediaKind::Book, "Dune");
        book.progress = Some(212);
        book.progress_total = Some(617);
        book.started_on = Some(earlier);
        book.set_status(Status::InProgress, today);
        assert_eq!(book.started_on, Some(earlier));
        book.set_status(Status::Finished, today);
        assert_eq!((book.progress, book.finished_on), (Some(617), Some(today)));
    }

    #[test]
    fn finishing_again_keeps_the_last_time() {
        let mut film = Item::new(MediaKind::Film, "Arrival");
        film.set_status(Status::Finished, jiff::civil::date(2023, 5, 2));
        assert_eq!(film.times_finished(), 1);
        film.finish_again(jiff::civil::date(2026, 12, 25));
        film.finish_again(jiff::civil::date(2026, 12, 25));
        assert_eq!(film.previous_finishes, [jiff::civil::date(2023, 5, 2)]);
        assert_eq!(film.finished_on, Some(jiff::civil::date(2026, 12, 25)));
        assert_eq!(film.times_finished(), 2);
        assert_eq!(film.finishes().len(), 2);
        assert_eq!(MediaKind::Game.again_label(), "Played again");
    }
}
