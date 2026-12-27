//! Well-known titles so a fresh library has something to explore.
//! Offered from the empty library screen; delete them whenever you like.

use jiff::{SignedDuration, Span, Timestamp, civil::Date};

use crate::model::{Item, MediaKind, Status};

struct Sample {
    kind: MediaKind,
    title: &'static str,
    creator: &'static str,
    year: i32,
    status: Status,
    /// Half stars, 1 to 10.
    rating: Option<u8>,
    progress: Option<u32>,
    total: Option<u32>,
    platform: &'static str,
    tags: &'static str,
    /// Days ago.
    started: Option<i64>,
    finished: Option<i64>,
    /// Days ago of earlier finishes.
    previous: &'static [i64],
    notes: &'static str,
    added: i64,
    updated: i64,
}

const BASE: Sample = Sample {
    kind: MediaKind::Book,
    title: "",
    creator: "",
    year: 0,
    status: Status::Planned,
    rating: None,
    progress: None,
    total: None,
    platform: "",
    tags: "",
    started: None,
    finished: None,
    previous: &[],
    notes: "",
    added: 0,
    updated: 0,
};

const SAMPLES: [Sample; 30] = [
    Sample {
        title: "Project Hail Mary",
        creator: "Andy Weir",
        year: 2021,
        status: Status::Finished,
        rating: Some(9),
        progress: Some(476),
        total: Some(476),
        platform: "Kindle",
        tags: "sci-fi, favourites",
        started: Some(46),
        finished: Some(31),
        notes: "Couldn't put it down.",
        added: 60,
        updated: 31,
        ..BASE
    },
    Sample {
        title: "Dune",
        creator: "Frank Herbert",
        year: 1965,
        status: Status::InProgress,
        progress: Some(212),
        total: Some(617),
        platform: "Paperback",
        tags: "sci-fi, classic",
        started: Some(9),
        added: 20,
        updated: 1,
        ..BASE
    },
    Sample {
        title: "The Cuckoo's Egg",
        creator: "Clifford Stoll",
        year: 1989,
        tags: "security, non-fiction",
        added: 12,
        updated: 12,
        ..BASE
    },
    Sample {
        title: "Countdown to Zero Day",
        creator: "Kim Zetter",
        year: 2014,
        status: Status::Finished,
        rating: Some(8),
        progress: Some(406),
        total: Some(406),
        platform: "Hardcover",
        tags: "security, non-fiction",
        started: Some(140),
        finished: Some(118),
        added: 150,
        updated: 118,
        ..BASE
    },
    Sample {
        title: "Neuromancer",
        creator: "William Gibson",
        year: 1984,
        status: Status::OnHold,
        progress: Some(120),
        total: Some(271),
        platform: "Paperback",
        tags: "cyberpunk",
        started: Some(70),
        added: 90,
        updated: 52,
        ..BASE
    },
    Sample {
        kind: MediaKind::Film,
        title: "Dune: Part Two",
        creator: "Denis Villeneuve",
        year: 2024,
        status: Status::Finished,
        rating: Some(10),
        platform: "Cinema",
        tags: "sci-fi",
        finished: Some(250),
        added: 260,
        updated: 250,
        ..BASE
    },
    Sample {
        kind: MediaKind::Film,
        title: "Blade Runner 2049",
        creator: "Denis Villeneuve",
        year: 2017,
        status: Status::Finished,
        rating: Some(9),
        platform: "Blu-ray",
        tags: "sci-fi",
        finished: Some(14),
        // Seen twice before.
        previous: &[420, 1150],
        added: 16,
        updated: 14,
        ..BASE
    },
    Sample {
        kind: MediaKind::Film,
        title: "Sneakers",
        creator: "Phil Alden Robinson",
        year: 1992,
        tags: "hacker films",
        added: 5,
        updated: 5,
        ..BASE
    },
    Sample {
        kind: MediaKind::Film,
        title: "Mad Max: Fury Road",
        creator: "George Miller",
        year: 2015,
        status: Status::Finished,
        rating: Some(9),
        platform: "Blu-ray",
        tags: "action",
        finished: Some(95),
        added: 100,
        updated: 95,
        ..BASE
    },
    Sample {
        kind: MediaKind::Show,
        title: "Severance",
        creator: "Dan Erickson",
        year: 2022,
        status: Status::InProgress,
        progress: Some(14),
        total: Some(19),
        platform: "Apple TV+",
        tags: "thriller",
        started: Some(21),
        added: 25,
        updated: 0,
        ..BASE
    },
    Sample {
        kind: MediaKind::Show,
        title: "Mr. Robot",
        creator: "Sam Esmail",
        year: 2015,
        status: Status::Finished,
        rating: Some(9),
        progress: Some(45),
        total: Some(45),
        tags: "hacking",
        started: Some(200),
        finished: Some(160),
        added: 210,
        updated: 160,
        ..BASE
    },
    Sample {
        kind: MediaKind::Show,
        title: "Andor",
        creator: "Tony Gilroy",
        year: 2022,
        total: Some(24),
        platform: "Disney+",
        tags: "star wars",
        added: 3,
        updated: 3,
        ..BASE
    },
    Sample {
        kind: MediaKind::Show,
        title: "Bluey",
        creator: "Joe Brumm",
        year: 2018,
        status: Status::InProgress,
        progress: Some(87),
        platform: "ABC iview",
        tags: "comfort",
        started: Some(40),
        added: 40,
        updated: 2,
        ..BASE
    },
    Sample {
        kind: MediaKind::Game,
        title: "Outer Wilds",
        creator: "Mobius Digital",
        year: 2019,
        status: Status::Finished,
        rating: Some(10),
        progress: Some(22),
        platform: "PC",
        tags: "exploration, favourites",
        started: Some(80),
        finished: Some(64),
        added: 85,
        updated: 64,
        ..BASE
    },
    Sample {
        kind: MediaKind::Game,
        title: "Hollow Knight: Silksong",
        creator: "Team Cherry",
        year: 2025,
        status: Status::InProgress,
        progress: Some(31),
        platform: "PC",
        tags: "metroidvania",
        started: Some(33),
        added: 34,
        updated: 1,
        ..BASE
    },
    Sample {
        kind: MediaKind::Game,
        title: "Baldur's Gate 3",
        creator: "Larian Studios",
        year: 2023,
        status: Status::OnHold,
        progress: Some(64),
        platform: "PC",
        tags: "rpg",
        started: Some(120),
        added: 125,
        updated: 45,
        ..BASE
    },
    Sample {
        kind: MediaKind::Game,
        title: "Elden Ring",
        creator: "FromSoftware",
        year: 2022,
        status: Status::Dropped,
        progress: Some(18),
        platform: "PS5",
        tags: "soulslike",
        started: Some(300),
        notes: "Stuck on the first big boss. Maybe one day.",
        added: 310,
        updated: 280,
        ..BASE
    },
    Sample {
        kind: MediaKind::Game,
        title: "Hades II",
        creator: "Supergiant Games",
        year: 2025,
        platform: "PC",
        tags: "roguelike",
        added: 8,
        updated: 8,
        ..BASE
    },
    // More plans, so every backlog has a queue. Each kind's backlog lines up
    // in the order listed here.
    Sample {
        title: "Piranesi",
        creator: "Susanna Clarke",
        year: 2020,
        platform: "Paperback",
        tags: "fantasy",
        notes: "Everyone says to go in knowing nothing.",
        added: 40,
        updated: 40,
        ..BASE
    },
    Sample {
        title: "Snow Crash",
        creator: "Neal Stephenson",
        year: 1992,
        platform: "Kindle",
        tags: "cyberpunk",
        added: 75,
        updated: 75,
        ..BASE
    },
    Sample {
        title: "The Left Hand of Darkness",
        creator: "Ursula K. Le Guin",
        year: 1969,
        tags: "sci-fi, classic",
        added: 120,
        updated: 120,
        ..BASE
    },
    Sample {
        kind: MediaKind::Film,
        title: "WarGames",
        creator: "John Badham",
        year: 1983,
        tags: "hacking",
        notes: "For the next movie night.",
        added: 28,
        updated: 28,
        ..BASE
    },
    Sample {
        kind: MediaKind::Film,
        title: "Ex Machina",
        creator: "Alex Garland",
        year: 2014,
        tags: "sci-fi",
        added: 52,
        updated: 52,
        ..BASE
    },
    Sample {
        kind: MediaKind::Film,
        title: "Perfect Days",
        creator: "Wim Wenders",
        year: 2023,
        added: 19,
        updated: 19,
        ..BASE
    },
    Sample {
        kind: MediaKind::Show,
        title: "Silo",
        creator: "Graham Yost",
        year: 2023,
        platform: "Apple TV+",
        tags: "sci-fi",
        added: 33,
        updated: 33,
        ..BASE
    },
    Sample {
        kind: MediaKind::Show,
        title: "Shōgun",
        creator: "Rachel Kondo and Justin Marks",
        year: 2024,
        total: Some(10),
        platform: "Disney+",
        tags: "drama",
        added: 14,
        updated: 14,
        ..BASE
    },
    Sample {
        kind: MediaKind::Show,
        title: "The Expanse",
        creator: "Mark Fergus and Hawk Ostby",
        year: 2015,
        total: Some(62),
        platform: "Prime Video",
        tags: "sci-fi",
        added: 95,
        updated: 95,
        ..BASE
    },
    Sample {
        kind: MediaKind::Game,
        title: "Disco Elysium",
        creator: "ZA/UM",
        year: 2019,
        platform: "PC",
        tags: "rpg",
        added: 90,
        updated: 90,
        ..BASE
    },
    Sample {
        kind: MediaKind::Game,
        title: "Tunic",
        creator: "Isometricorp Games",
        year: 2022,
        platform: "PC",
        tags: "adventure",
        added: 60,
        updated: 60,
        ..BASE
    },
    Sample {
        kind: MediaKind::Game,
        title: "Pentiment",
        creator: "Obsidian Entertainment",
        year: 2022,
        platform: "PC",
        added: 44,
        updated: 44,
        ..BASE
    },
];

pub fn sample_items(today: Date) -> Vec<Item> {
    let now = Timestamp::now();
    let date = |days: i64| today.checked_sub(Span::new().days(days)).unwrap_or(today);
    let time = |days: i64| {
        now.checked_sub(SignedDuration::from_hours(days * 24))
            .unwrap_or(now)
    };
    SAMPLES
        .iter()
        .map(|sample| Item {
            id: None,
            kind: sample.kind,
            title: sample.title.into(),
            creator: sample.creator.into(),
            year: Some(sample.year),
            status: sample.status,
            rating: sample.rating,
            progress: sample.progress,
            progress_total: sample.total,
            platform: sample.platform.into(),
            tags: sample.tags.into(),
            started_on: sample.started.map(date),
            finished_on: sample.finished.map(date),
            previous_finishes: {
                let mut days: Vec<Date> = sample.previous.iter().map(|&days| date(days)).collect();
                days.sort();
                days
            },
            notes: sample.notes.into(),
            created_at: time(sample.added),
            updated_at: time(sample.updated),
            cover: None,
            cover_locked: false,
            cover_checked_at: None,
            backlog_rank: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MAX_RATING;

    #[test]
    fn samples_are_consistent() {
        let today = jiff::civil::date(2026, 12, 20);
        let items = sample_items(today);
        assert_eq!(items.len(), SAMPLES.len());
        for kind in MediaKind::ALL {
            assert!(items.iter().any(|item| item.kind == kind));
        }
        for item in &items {
            assert!(!item.title.is_empty());
            assert!(item.rating.is_none_or(|r| (1..=MAX_RATING).contains(&r)));
            if let (Some(done), Some(total)) = (item.progress, item.progress_total) {
                assert!(done <= total, "{}", item.title);
            }
            if let (Some(start), Some(end)) = (item.started_on, item.finished_on) {
                assert!(start <= end, "{}", item.title);
            }
            assert!(item.created_at <= item.updated_at, "{}", item.title);
            assert_eq!(
                item.finished_on.is_some(),
                item.status == Status::Finished,
                "{}",
                item.title
            );
        }
    }
}
