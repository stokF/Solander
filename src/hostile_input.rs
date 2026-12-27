//! Feeds damaged and hostile versions of everything the app reads from outside
//! (exports, websites' answers, pictures) through the code that reads them.
//! Whatever comes in, nothing may panic, and what comes out must be fit to
//! store and show.
//!
//! The damage is random but the same on every run. To look further, run it for
//! longer: `SOLANDER_ROUNDS=20000 cargo test --release --lib hostile`.

use serde_json::{Value, json};

use crate::{
    covers::{imaging, sources},
    db::Database,
    episodes::Guide,
    import::{Batch, files, goodreads, letterboxd, merge, steam},
    links,
};

/// A small random number generator (xorshift), so no crate is needed for one.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number from 0 up to, but not including, `limit`.
    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }

    fn pick<'a, T>(&mut self, choices: &'a [T]) -> &'a T {
        &choices[self.below(choices.len())]
    }
}

fn rounds() -> u64 {
    std::env::var("SOLANDER_ROUNDS")
        .ok()
        .and_then(|rounds| rounds.parse().ok())
        .unwrap_or(150)
}

const NASTY: &[&str] = &[
    "\"",
    "\"\"\"",
    ",",
    "\n",
    "\r\n",
    "\0",
    "\u{7}",
    "\u{202e}",
    "\u{2066}",
    "\u{feff}",
    "<",
    "<br/>",
    "</",
    "&",
    "&#",
    "&#x110000;",
    "&#0;",
    "&#xd800;",
    "=1+1",
    "-1",
    "0",
    "1e400",
    "NaN",
    "4294967296",
    "99999999999999999999999",
    "9999/99/99",
    "0000-00-00",
    "../../../../Windows/win.ini",
    "https://boxd.it/\" --flag",
    "é",
    "ß",
    "\u{1f468}\u{200d}\u{1f469}",
    "İ",
    "(#",
    ")",
];

/// Changes a few bytes: flips, cuts, repeats and nasty insertions.
fn damage(bytes: &[u8], random: &mut Random) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    for _ in 0..=random.below(6) {
        let at = random.below(bytes.len() + 1);
        let length = random.below(40).min(bytes.len() - at);
        match random.below(6) {
            0 if at < bytes.len() => bytes[at] = random.next() as u8,
            1 => drop(bytes.drain(at..at + length)),
            2 => {
                let piece = bytes[at..at + length].to_vec();
                let to = random.below(bytes.len() + 1);
                bytes.splice(to..to, piece);
            }
            3 if random.below(8) == 0 => bytes.truncate(at),
            _ => {
                let nasty = random.pick(NASTY).repeat(1 + random.below(3));
                bytes.splice(at..at, nasty.into_bytes());
            }
        }
    }
    bytes
}

/// Swaps a few of an answer's values for something else.
fn tamper(value: &mut Value, random: &mut Random) {
    if random.below(12) == 0 {
        *value = match random.below(9) {
            0 => Value::Null,
            1 => json!(-1),
            2 => json!(u64::MAX),
            3 => json!(i64::MIN),
            4 => json!(1e308),
            5 => json!([]),
            6 => json!({ "id": [[[]]] }),
            7 => json!("é".repeat(random.below(3_000))),
            _ => json!(*random.pick(NASTY)),
        };
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                tamper(item, random);
            }
        }
        Value::Object(fields) => {
            for (_, field) in fields {
                tamper(field, random);
            }
        }
        _ => {}
    }
}

/// What's read from a file can be planned, saved, loaded again and linked to.
fn check_batch(batch: &Batch) {
    for record in &batch.records {
        let fields = &record.fields;
        for line in [&fields.title, &fields.creator, &fields.platform]
            .into_iter()
            .chain(&fields.tags)
        {
            assert!(line.chars().count() <= 501, "{line:?}");
            assert!(
                !line.contains(|c: char| c.is_control() || c == '\u{202e}'),
                "{line:?}"
            );
        }
        assert!(!fields.title.is_empty());
        assert!(fields.rating.is_none_or(|half| (1..=10).contains(&half)));
        if let Some(page) = batch.source.page(&record.ext_id, record.hint.as_deref()) {
            assert!(links::is_known_page(&page), "{page}");
        }
    }
    let db = Database::open_in_memory().unwrap();
    let plan = merge::plan(batch, &[], &[], |_| true);
    for step in &plan.steps {
        let _ = step.summary();
    }
    db.apply_plan(batch.source, &plan).unwrap();
    let (items, links) = (db.items().unwrap(), db.links().unwrap());
    assert_eq!(items.len(), plan.added());
    // Importing the same file again finds nothing new to do.
    let again = merge::plan(batch, &items, &links, |_| true);
    assert_eq!(again.added(), 0);
}

#[test]
fn exports() {
    let mut random = Random(0x5EED_CAFE);
    let mut read = 0;
    for _ in 0..rounds() {
        for (name, original) in [
            ("goodreads_library_export.csv", goodreads::tests::EXPORT),
            ("watched.csv", letterboxd::tests::WATCHED),
            ("ratings.csv", letterboxd::tests::RATINGS),
            ("diary.csv", letterboxd::tests::DIARY),
            ("reviews.csv", letterboxd::tests::REVIEWS),
        ] {
            let damaged = damage(original.as_bytes(), &mut random);
            if let Ok(batch) = files::read_files(vec![(name.to_owned(), damaged)]) {
                check_batch(&batch);
                read += batch.records.len();
            }
        }
        let zip = damage(&letterboxd::tests::export_zip(), &mut random);
        if let Ok(batch) = files::read_files(vec![("letterboxd.zip".to_owned(), zip)]) {
            check_batch(&batch);
        }
    }
    assert!(read > 0, "the damage left nothing to read");
}

#[test]
fn answers_from_websites() {
    let books = json!({ "docs": [{ "key": "/works/OL1W", "title": "Dune", "cover_i": 1,
        "author_name": ["Frank Herbert"], "first_publish_year": 1965, "number_of_pages_median": 600 }] });
    let films = json!({ "results": [{ "trackId": 1, "trackName": "Arrival", "artistName": "X",
        "releaseDate": "2016-11-11T08:00:00Z", "artworkUrl100": "https://a.mzstatic.com/100x100bb.jpg" }] });
    let shows = json!([{ "show": { "id": 1, "name": "Severance", "premiered": "2022-02-18",
        "image": { "original": "https://static.tvmaze.com/a.jpg", "medium": "https://static.tvmaze.com/b.jpg" } } }]);
    let episodes = json!([
        { "season": 1, "number": 1, "name": "One", "type": "regular", "airdate": "2022-02-18" },
        { "season": 1, "number": 2, "name": "Two", "type": "regular", "airdate": "2032-02-18" }]);
    let search = json!({ "items": [{ "type": "app", "id": 753640, "name": "Outer Wilds" }] });
    let games = json!({ "response": { "store_items": [{ "appid": 753640,
        "release": { "original_release_date": 1559001600, "steam_release_date": 1592438400 },
        "basic_info": { "developers": [{ "name": "Mobius Digital" }] },
        "assets": { "asset_url_format": "steam/apps/753640/${FILENAME}", "header": "x.jpg" } }] } });
    let owned = json!({ "response": { "game_count": 1, "games": [
        { "appid": 1, "name": "TUNIC\u{2122}", "playtime_forever": 90, "playtime_2weeks": 1 }] } });
    let today = jiff::civil::date(2026, 12, 27);
    let mut random = Random(0xBAD_F00D);
    for _ in 0..rounds() * 10 {
        let mut answer = |original: &Value| {
            let mut value = original.clone();
            tamper(&mut value, &mut random);
            value
        };
        let bases = ["https://shared.akamai.steamstatic.com/".to_owned()];
        let mut found = sources::parse_open_library(&answer(&books), "https://covers.example");
        found.extend(sources::parse_itunes(&answer(&films)));
        found.extend(sources::parse_tvmaze(&answer(&shows)));
        found.extend(sources::parse_steam_search(&answer(&search), &bases));
        for candidate in &found {
            assert!(candidate.label().chars().count() < 1_100);
            assert!(candidate.year.is_none_or(|year| (1..=9999).contains(&year)));
        }
        let _ = sources::parse_steam_items(&answer(&games), &bases);
        let guide = Guide::parse(&answer(&episodes));
        for watched in [0, 1, 2, u32::MAX] {
            let _ = guide.note(watched, crate::model::Status::InProgress, today);
        }
        if let Ok(games) = steam::parse_owned_games(&answer(&owned)) {
            check_batch(&steam::batch(&steam::Library {
                steam_id: "1".to_owned(),
                games,
            }));
        }
    }
}

#[test]
fn pictures() {
    let picture = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(64, 96, |x, y| {
        image::Rgb([(x * 3) as u8, (y * 2) as u8, (x ^ y) as u8])
    }));
    let mut random = Random(0xFACADE);
    for format in [
        image::ImageFormat::Jpeg,
        image::ImageFormat::Png,
        image::ImageFormat::WebP,
    ] {
        let mut original = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut original, format).unwrap();
        let original = original.into_inner();
        assert!(imaging::decode(&original).is_ok());
        for _ in 0..rounds() {
            if let Ok(image) = imaging::decode(&damage(&original, &mut random)) {
                let _ = imaging::fit_cover(&image, 60, 90);
            }
        }
    }
}
