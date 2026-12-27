//! Letterboxd's export. On letterboxd.com: Settings, then Data, then Export
//! your data, which downloads a ZIP of CSV files named like
//! `letterboxd-yourname-2026-12-25-01-23-utc.zip`.

use std::{
    collections::{BTreeSet, HashMap},
    io::{Cursor, Read},
};

use jiff::civil::Date;

use super::{Batch, Fields, Record, Source, text};
use crate::model::Status;

/// Where the export button is.
pub const EXPORT_PAGE: &str = "https://letterboxd.com/settings/data/";

/// Everything read from the ZIP, unpacked. Real exports are a few megabytes;
/// a small ZIP can be built to unpack to gigabytes and fill up memory.
const MAX_UNPACKED_BYTES: u64 = 100 * 1024 * 1024;
/// Lists, likes and deleted entries are files of their own, so there can be
/// many, but never this many.
const MAX_ENTRIES: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Watched,
    Watchlist,
    Ratings,
    Diary,
    Reviews,
}

impl Part {
    /// Which file this is, from its name. Files that don't matter here
    /// (comments, likes, lists, profile) give `None`.
    fn from_name(name: &str) -> Option<Self> {
        let name = name.to_lowercase();
        if !name.ends_with(".csv") {
            return None;
        }
        [
            ("watchlist", Self::Watchlist),
            ("watched", Self::Watched),
            ("ratings", Self::Ratings),
            ("diary", Self::Diary),
            ("reviews", Self::Reviews),
        ]
        .into_iter()
        .find(|(word, _)| name.contains(word))
        .map(|(_, part)| part)
    }
}

/// Whether a CSV header row is Letterboxd's.
pub fn is_export(headers: &[String]) -> bool {
    ["Name", "Year", "Letterboxd URI"]
        .iter()
        .all(|wanted| headers.iter().any(|header| header == wanted))
}

/// Reads the ZIP as Letterboxd sends it.
pub fn read_zip(bytes: &[u8], origin: &str) -> Result<Batch, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "This file isn't a ZIP archive the app can read.".to_owned())?;
    let too_big = || "This ZIP is too big to be a Letterboxd export.".to_owned();
    if archive.len() > MAX_ENTRIES {
        return Err(too_big());
    }
    let mut files = Vec::new();
    let mut room = MAX_UNPACKED_BYTES;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| format!("Couldn't read the ZIP: {error}"))?;
        if !entry.is_file() {
            continue;
        }
        // Only the files at the top (or in one folder, if it was zipped up
        // again): deleted/, orphaned/, likes/ and lists/ hold other things.
        let Ok(path) = entry.name() else {
            continue;
        };
        let path = path.replace('\\', "/");
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let Some((name, folders)) = parts.split_last() else {
            continue;
        };
        let skip_folder = folders.iter().any(|folder| {
            matches!(
                folder.to_lowercase().as_str(),
                "deleted" | "orphaned" | "likes" | "lists"
            )
        });
        if folders.len() > 1 || skip_folder || Part::from_name(name).is_none() {
            continue;
        }
        let name = (*name).to_owned();
        // Counts what actually comes out, not the size the ZIP claims.
        let mut data = Vec::new();
        entry
            .take(room + 1)
            .read_to_end(&mut data)
            .map_err(|error| format!("Couldn't read the ZIP: {error}"))?;
        room = room.checked_sub(data.len() as u64).ok_or_else(too_big)?;
        files.push((name, data));
    }
    if files.is_empty() {
        return Err(
            "This ZIP isn't a Letterboxd export: it has no watched, watchlist or diary file."
                .to_owned(),
        );
    }
    read_files(&files, origin)
}

/// Reads CSV files from the export, given as (file name, contents). The
/// files describe the same films from different angles, so they're combined.
pub fn read_files(files: &[(String, Vec<u8>)], origin: &str) -> Result<Batch, String> {
    let mut films: Vec<Film> = Vec::new();
    let mut index: HashMap<(String, Option<i32>), usize> = HashMap::new();
    let mut skipped = 0;
    // Watched and watchlist first, so their film links are seen first.
    let mut parts: Vec<(Part, &(String, Vec<u8>))> = files
        .iter()
        .filter_map(|file| Some((Part::from_name(&file.0)?, file)))
        .collect();
    parts.sort_by_key(|(part, _)| *part as u8);
    if parts.is_empty() {
        return Err("These aren't files from a Letterboxd export.".to_owned());
    }
    for (part, (name, data)) in parts {
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .from_reader(data.as_slice());
        let headers: Vec<String> = reader
            .headers()
            .map_err(|error| format!("Couldn't read {name}: {error}"))?
            .iter()
            .map(|header| header.trim_start_matches('\u{feff}').trim().to_owned())
            .collect();
        if !is_export(&headers) {
            return Err(format!("“{name}” isn't from a Letterboxd export."));
        }
        let column = |wanted: &str| headers.iter().position(|header| header == wanted);
        let columns = Columns {
            date: column("Date"),
            name: column("Name"),
            year: column("Year"),
            uri: column("Letterboxd URI"),
            rating: column("Rating"),
            tags: column("Tags"),
            watched_date: column("Watched Date"),
            review: column("Review"),
        };
        for row in reader.records() {
            let row = row.map_err(|error| format!("Couldn't read {name}: {error}"))?;
            let get = |column: Option<usize>| column.and_then(|i| row.get(i)).map_or("", str::trim);
            let title = text::one_line(get(columns.name));
            if title.is_empty() {
                skipped += 1;
                continue;
            }
            let year = get(columns.year).parse().ok().and_then(text::year);
            let key = (text::title_key(&title), year);
            let film = match index.get(&key) {
                Some(&at) => &mut films[at],
                None => {
                    index.insert(key, films.len());
                    films.push(Film::new(title, year));
                    films.last_mut().expect("just pushed")
                }
            };
            let date = text::parse_date(get(columns.date));
            let watched_on = text::parse_date(get(columns.watched_date)).or(date);
            let rating = rating(get(columns.rating));
            match part {
                Part::Watched => {
                    film.watched = true;
                    film.logged = earliest(film.logged, date);
                    film.link = film.link.take().or_else(|| short_link(get(columns.uri)));
                }
                Part::Watchlist => {
                    film.watchlist = earliest(film.watchlist, date).or(Some(Date::MIN));
                    film.link = film.link.take().or_else(|| short_link(get(columns.uri)));
                }
                Part::Ratings => {
                    // Rating a film on Letterboxd marks it watched.
                    film.watched = true;
                    film.rating = rating.or(film.rating);
                    film.link = film.link.take().or_else(|| short_link(get(columns.uri)));
                }
                Part::Diary | Part::Reviews => {
                    film.watched = true;
                    if let Some(day) = watched_on {
                        film.diary.push(day);
                    }
                    if film.diary_rating.is_none_or(|(day, _)| watched_on >= day)
                        && let Some(rating) = rating
                    {
                        film.diary_rating = Some((watched_on, rating));
                    }
                    film.tags.extend(text::split_tags(get(columns.tags)));
                    let review = text::plain_text(get(columns.review));
                    if !review.is_empty()
                        && film
                            .review
                            .as_ref()
                            .is_none_or(|(day, _)| watched_on >= *day)
                    {
                        film.review = Some((watched_on, review));
                    }
                }
            }
        }
    }
    let records = films.into_iter().filter_map(Film::into_record).collect();
    Ok(Batch {
        source: Source::Letterboxd,
        origin: origin.to_owned(),
        records,
        skipped,
    })
}

struct Columns {
    date: Option<usize>,
    name: Option<usize>,
    year: Option<usize>,
    uri: Option<usize>,
    rating: Option<usize>,
    tags: Option<usize>,
    watched_date: Option<usize>,
    review: Option<usize>,
}

/// Everything the export says about one film.
struct Film {
    title: String,
    year: Option<i32>,
    /// The film's boxd.it short link, e.g. "boxd.it/2bfi".
    link: Option<String>,
    watched: bool,
    /// When it was marked watched.
    logged: Option<Date>,
    /// When it went on the watchlist.
    watchlist: Option<Date>,
    rating: Option<u8>,
    /// The latest diary entry's rating, for films rated only there.
    diary_rating: Option<(Option<Date>, u8)>,
    /// Days you watched it, from the diary.
    diary: Vec<Date>,
    tags: BTreeSet<String>,
    review: Option<(Option<Date>, String)>,
}

impl Film {
    fn new(title: String, year: Option<i32>) -> Self {
        Self {
            title,
            year,
            link: None,
            watched: false,
            logged: None,
            watchlist: None,
            rating: None,
            diary_rating: None,
            diary: Vec::new(),
            tags: BTreeSet::new(),
            review: None,
        }
    }

    fn into_record(self) -> Option<Record> {
        let status = if self.watched {
            Status::Finished
        } else if self.watchlist.is_some() {
            Status::Planned
        } else {
            return None;
        };
        // No film ids in the export, so the title and year stand in for one.
        let ext_id = format!(
            "{}|{}",
            text::title_key(&self.title),
            self.year.map(|year| year.to_string()).unwrap_or_default()
        );
        let added_on = if self.watched {
            earliest(self.logged, self.diary.iter().min().copied())
        } else {
            self.watchlist.filter(|&day| day != Date::MIN)
        };
        let finished_on = self.diary.iter().max().copied();
        // Every diary entry is a watch; the latest is the finish date.
        let mut previous_finishes = self.diary.clone();
        crate::model::tidy_finishes(&mut previous_finishes, finished_on);
        let fields = Fields {
            title: self.title,
            year: self.year,
            status: Some(status),
            rating: self.rating.or(self.diary_rating.map(|(_, rating)| rating)),
            tags: self.tags.into_iter().collect(),
            finished_on,
            previous_finishes,
            notes: self.review.map(|(_, review)| review).unwrap_or_default(),
            ..Fields::default()
        };
        let mut record = Record::new(ext_id, fields);
        record.added_on = added_on;
        record.hint = self.link;
        Some(record)
    }
}

/// Letterboxd ratings are 0.5 to 5 stars; the library counts half stars.
fn rating(cell: &str) -> Option<u8> {
    let stars: f32 = cell.parse().ok()?;
    let halves = (stars * 2.0).round();
    (1.0..=10.0).contains(&halves).then_some(halves as u8)
}

/// "https://boxd.it/2bfi" becomes "boxd.it/2bfi".
fn short_link(uri: &str) -> Option<String> {
    let link = uri
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');
    (link.starts_with("boxd.it/") && link.len() > "boxd.it/".len()).then(|| link.to_owned())
}

fn earliest(a: Option<Date>, b: Option<Date>) -> Option<Date> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use jiff::civil::date;
    use std::io::Write;

    pub const WATCHED: &str = "Date,Name,Year,Letterboxd URI
2023-05-02,Arrival,2016,https://boxd.it/aB3c
2024-03-10,Dune: Part Two,2024,https://boxd.it/dP2t
2024-08-01,Perfect Days,2023,https://boxd.it/pD23
";
    pub const WATCHLIST: &str = "Date,Name,Year,Letterboxd URI
2025-01-04,Ex Machina,2014,https://boxd.it/eX14
2024-11-20,WarGames,1983,https://boxd.it/wG83
";
    pub const RATINGS: &str = "Date,Name,Year,Letterboxd URI,Rating
2023-05-02,Arrival,2016,https://boxd.it/aB3c,4.5
2024-03-10,Dune: Part Two,2024,https://boxd.it/dP2t,5
";
    pub const DIARY: &str = "Date,Name,Year,Letterboxd URI,Rating,Rewatch,Tags,Watched Date
2024-03-11,Dune: Part Two,2024,https://boxd.it/6Xyz1,5,,\"cinema, imax\",2024-03-09
2024-08-02,Perfect Days,2023,https://boxd.it/6Xyz2,4,,,2024-08-01
2025-02-14,Perfect Days,2023,https://boxd.it/6Xyz3,4.5,Yes,rewatch,2025-02-14
";
    pub const REVIEWS: &str = "Date,Name,Year,Letterboxd URI,Rating,Rewatch,Review,Tags,Watched Date
2024-03-11,Dune: Part Two,2024,https://boxd.it/6Xyz1,5,,\"The <b>sandworm</b> ride.<br/>Wow.\",\"cinema, imax\",2024-03-09
";

    /// A ZIP laid out the way Letterboxd's is, with folders that should be ignored.
    pub fn export_zip() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, contents) in [
            ("profile.csv", "Date Joined,Username\n2020-01-01,finn\n"),
            ("watched.csv", WATCHED),
            ("watchlist.csv", WATCHLIST),
            ("ratings.csv", RATINGS),
            ("diary.csv", DIARY),
            ("reviews.csv", REVIEWS),
            (
                "deleted/diary.csv",
                "Date,Name,Year,Letterboxd URI\n2020-01-01,Cats,2019,https://boxd.it/x\n",
            ),
            (
                "likes/films.csv",
                "Date,Name,Year,Letterboxd URI\n2020-01-01,Heat,1995,https://boxd.it/y\n",
            ),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(contents.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_the_zip_and_combines_its_files() {
        let batch = read_zip(&export_zip(), "letterboxd-finn.zip").unwrap();
        assert_eq!(batch.source, Source::Letterboxd);
        let titles: Vec<&str> = batch
            .records
            .iter()
            .map(|r| r.fields.title.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "Arrival",
                "Dune: Part Two",
                "Perfect Days",
                "Ex Machina",
                "WarGames"
            ],
            "one record per film, and nothing from deleted/ or likes/"
        );
        let film = |title: &str| {
            batch
                .records
                .iter()
                .find(|r| r.fields.title == title)
                .unwrap()
        };

        let arrival = film("Arrival");
        assert_eq!(arrival.fields.status, Some(Status::Finished));
        assert_eq!(arrival.fields.rating, Some(9));
        assert_eq!(
            arrival.fields.finished_on, None,
            "no diary entry, so no date"
        );
        assert_eq!(arrival.added_on, Some(date(2023, 5, 2)));
        assert_eq!(arrival.hint.as_deref(), Some("boxd.it/aB3c"));
        assert_eq!(arrival.ext_id, "arrival|2016");

        let dune = film("Dune: Part Two");
        assert_eq!(
            dune.fields.finished_on,
            Some(date(2024, 3, 9)),
            "the watched date"
        );
        assert_eq!(dune.fields.rating, Some(10));
        assert_eq!(dune.fields.tags, ["cinema", "imax"]);
        assert_eq!(dune.fields.notes, "The sandworm ride.\nWow.");
        assert_eq!(
            dune.hint.as_deref(),
            Some("boxd.it/dP2t"),
            "the film's link, not the diary entry's"
        );

        let perfect_days = film("Perfect Days");
        assert_eq!(
            perfect_days.fields.finished_on,
            Some(date(2025, 2, 14)),
            "the latest watch"
        );
        assert_eq!(
            perfect_days.fields.previous_finishes,
            [date(2024, 8, 1)],
            "the rewatch is kept"
        );
        assert!(
            dune.fields.previous_finishes.is_empty(),
            "the review and the diary entry are the same watch"
        );
        assert_eq!(
            perfect_days.fields.rating,
            Some(9),
            "not in ratings.csv, so the latest diary rating"
        );

        let ex_machina = film("Ex Machina");
        assert_eq!(ex_machina.fields.status, Some(Status::Planned));
        assert_eq!(ex_machina.added_on, Some(date(2025, 1, 4)));
    }

    #[test]
    fn diary_ratings_count_when_ratings_csv_is_missing() {
        let files = vec![("diary.csv".to_owned(), DIARY.as_bytes().to_vec())];
        let batch = read_files(&files, "diary.csv").unwrap();
        let perfect_days = batch
            .records
            .iter()
            .find(|r| r.fields.title == "Perfect Days")
            .unwrap();
        assert_eq!(
            perfect_days.fields.rating,
            Some(9),
            "the latest diary rating, 4.5 stars"
        );
        assert_eq!(perfect_days.fields.tags, ["rewatch"]);
    }

    #[test]
    fn half_star_ratings_are_kept() {
        assert_eq!(rating("0.5"), Some(1));
        assert_eq!(rating("3.5"), Some(7));
        assert_eq!(rating("5"), Some(10));
        assert_eq!(rating(""), None);
        assert_eq!(rating("0"), None);
    }

    #[test]
    fn other_zips_are_turned_down() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("notes.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"hello").unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(read_zip(&bytes, "other.zip").is_err());
        assert!(read_zip(b"not a zip", "other.zip").is_err());
    }

    #[test]
    fn small_zips_that_unpack_to_something_huge_are_turned_down() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let filler = vec![b' '; 1024 * 1024];
        for name in ["watched.csv", "watchlist.csv", "ratings.csv"] {
            zip.start_file(name, options).unwrap();
            zip.write_all(WATCHED.as_bytes()).unwrap();
            for _ in 0..50 {
                zip.write_all(&filler).unwrap();
            }
        }
        let bytes = zip.finish().unwrap().into_inner();
        assert!(bytes.len() < 1024 * 1024, "{} bytes", bytes.len());
        let error = read_zip(&bytes, "letterboxd-finn.zip").unwrap_err();
        assert!(error.contains("too big"), "{error}");
    }
}
