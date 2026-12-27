//! Goodreads' library export. On goodreads.com: My Books, then Import and
//! export, then Export Library, which downloads `goodreads_library_export.csv`.

use std::collections::HashMap;

use super::{Batch, Fields, Record, Source, text};
use crate::model::Status;

/// Where the export button is.
pub const EXPORT_PAGE: &str = "https://www.goodreads.com/review/import";

/// Shelves every Goodreads account has. Any others become tags.
const STANDARD_SHELVES: [&str; 3] = ["read", "currently-reading", "to-read"];

/// Whether a CSV header row is Goodreads'.
pub fn is_export(headers: &[String]) -> bool {
    ["Book Id", "Title", "Exclusive Shelf"]
        .iter()
        .all(|wanted| headers.iter().any(|header| header == wanted))
}

pub fn read(bytes: &[u8], origin: &str) -> Result<Batch, String> {
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
    let headers: Vec<String> = reader
        .headers()
        .map_err(|error| format!("Couldn't read the file: {error}"))?
        .iter()
        .map(|header| header.trim_start_matches('\u{feff}').trim().to_owned())
        .collect();
    if !is_export(&headers) {
        return Err("This isn't a Goodreads library export.".to_owned());
    }
    let columns: HashMap<&str, usize> = headers
        .iter()
        .enumerate()
        .map(|(index, header)| (header.as_str(), index))
        .collect();
    let mut records = Vec::new();
    let mut skipped = 0;
    for row in reader.records() {
        let row = row.map_err(|error| format!("Couldn't read the file: {error}"))?;
        let row = Row {
            row: &row,
            columns: &columns,
        };
        match record(&row) {
            Some(record) => records.push(record),
            None => skipped += 1,
        }
    }
    Ok(Batch {
        source: Source::Goodreads,
        origin: origin.to_owned(),
        records,
        skipped,
    })
}

struct Row<'a> {
    row: &'a csv::StringRecord,
    columns: &'a HashMap<&'a str, usize>,
}

impl<'a> Row<'a> {
    fn get(&self, column: &str) -> &'a str {
        self.columns
            .get(column)
            .and_then(|&index| self.row.get(index))
            .map_or("", str::trim)
    }
}

fn record(row: &Row<'_>) -> Option<Record> {
    let title = text::one_line(text::strip_series(row.get("Title")));
    if title.is_empty() {
        return None;
    }
    let shelf = row.get("Exclusive Shelf").to_lowercase();
    let status = shelf_status(&shelf);
    let pages = row
        .get("Number of Pages")
        .parse()
        .ok()
        .and_then(text::amount);
    let tags = text::split_tags(row.get("Bookshelves"))
        .into_iter()
        .filter(|tag| {
            let tag = tag.to_lowercase();
            tag != shelf && !STANDARD_SHELVES.contains(&tag.as_str())
        })
        .collect();
    let notes = [row.get("My Review"), row.get("Private Notes")]
        .into_iter()
        .map(text::plain_text)
        .filter(|note| !note.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let isbn = isbn(row.get("ISBN13")).or_else(|| isbn(row.get("ISBN")));
    let fields = Fields {
        creator: text::one_line(row.get("Author")),
        year: ["Original Publication Year", "Year Published"]
            .into_iter()
            .find_map(|column| row.get(column).parse().ok().and_then(text::year)),
        status: Some(status),
        rating: row
            .get("My Rating")
            .parse::<u8>()
            .ok()
            .filter(|stars| (1..=5).contains(stars))
            .map(|stars| stars * 2),
        progress: if status == Status::Finished {
            pages
        } else {
            None
        },
        progress_total: pages,
        platform: text::one_line(row.get("Binding")),
        tags,
        // Not in every export, but used when it is.
        started_on: text::parse_date(row.get("Date Started")),
        finished_on: if status == Status::Finished {
            text::parse_date(row.get("Date Read"))
        } else {
            None
        },
        notes,
        title,
        // Goodreads only exports how many times, not when.
        previous_finishes: Vec::new(),
    };
    let ext_id = match row.get("Book Id") {
        "" => match &isbn {
            Some(isbn) => format!("isbn:{isbn}"),
            None => format!("title:{}", text::title_key(&fields.title)),
        },
        id => text::one_line(id),
    };
    let mut record = Record::new(ext_id, fields);
    record.added_on = text::parse_date(row.get("Date Added"));
    // Only the to-read order matters: it becomes the backlog's.
    if status == Status::Planned {
        record.queue_position = shelf_position(row.get("Bookshelves with positions"), &shelf);
    }
    record.hint = isbn;
    Some(record)
}

/// The shelf a book is on decides its status. Custom exclusive shelves are
/// read by name: "did-not-finish" means dropped, "on-hold" means on hold.
fn shelf_status(shelf: &str) -> Status {
    match shelf {
        "read" => Status::Finished,
        "currently-reading" => Status::InProgress,
        "to-read" | "" => Status::Planned,
        custom => {
            let has = |words: &[&str]| words.iter().any(|word| custom.contains(word));
            if has(&[
                "dnf",
                "did-not-finish",
                "abandon",
                "dropped",
                "gave-up",
                "quit",
            ]) {
                Status::Dropped
            } else if has(&["hold", "paus"]) {
                Status::OnHold
            } else if has(&["currently"]) {
                Status::InProgress
            } else {
                Status::Planned
            }
        }
    }
}

/// A book's place on a shelf: "to-read (#12), favourites (#3)" has it 12th on to-read.
fn shelf_position(positions: &str, shelf: &str) -> Option<u32> {
    positions.split(',').find_map(|entry| {
        let (name, rest) = entry.trim().split_once(" (#")?;
        if !name.trim().eq_ignore_ascii_case(shelf) {
            return None;
        }
        rest.trim_end_matches(')').trim().parse().ok()
    })
}

/// Goodreads writes ISBNs as `="9780441013593"` so spreadsheets keep the digits.
fn isbn(cell: &str) -> Option<String> {
    let digits: String = cell
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase();
    let valid = match digits.len() {
        13 => digits.bytes().all(|b| b.is_ascii_digit()),
        10 => {
            digits[..9].bytes().all(|b| b.is_ascii_digit())
                && matches!(digits.as_bytes()[9], b'0'..=b'9' | b'X')
        }
        _ => false,
    };
    valid.then_some(digits)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use jiff::civil::date;

    /// Rows as Goodreads writes them, quirks included.
    pub const EXPORT: &str = "\u{feff}Book Id,Title,Author,Author l-f,Additional Authors,ISBN,ISBN13,My Rating,Average Rating,Publisher,Binding,Number of Pages,Year Published,Original Publication Year,Date Read,Date Added,Bookshelves,Bookshelves with positions,Exclusive Shelf,My Review,Spoiler,Private Notes,Read Count,Owned Copies
44767458,\"Dune (Dune, #1)\",Frank Herbert,\"Herbert, Frank\",,\"=\"\"0441013597\"\"\",\"=\"\"9780441013593\"\"\",5,4.27,Ace,Paperback,658,2005,1965,2023/03/14,2022/11/02,\"sci-fi, favourites\",\"sci-fi (#3), favourites (#1)\",read,\"Still the best.<br/><br/>The <i>spice</i> &amp; the sand.\",,Lent to Sam,1,0
54493401,Project Hail Mary,Andy  Weir,\"Weir, Andy\",,\"=\"\"0593135202\"\"\",\"=\"\"9780593135204\"\"\",0,4.52,Ballantine Books,Hardcover,496,2021,2021,,2024/01/20,currently-reading,currently-reading (#1),currently-reading,,,,0,0
49628,Snow Crash,Neal Stephenson,\"Stephenson, Neal\",,\"=\"\"\"\"\",\"=\"\"\"\"\",0,4.02,Bantam,Kindle Edition,440,2000,1992,,2025/06/01,to-read,to-read (#2),to-read,,,,0,0
40864002,Piranesi,Susanna Clarke,\"Clarke, Susanna\",,\"=\"\"1635575630\"\"\",\"=\"\"9781635575637\"\"\",0,4.21,Bloomsbury,Hardcover,272,2020,2020,,2025/07/09,to-read,to-read (#1),to-read,,,,0,0
7332,The Silmarillion,J.R.R. Tolkien,\"Tolkien, J.R.R.\",,,,2,3.9,Mariner,Paperback,365,2001,1977,,2019/02/11,did-not-finish,did-not-finish (#1),did-not-finish,,,,0,0
99,,Nobody,,,,,0,0,,,,,,,2020/01/01,,,read,,,,0,0
";

    fn batch() -> Batch {
        read(EXPORT.as_bytes(), "goodreads_library_export.csv").unwrap()
    }

    #[test]
    fn reads_every_column_that_matters() {
        let batch = batch();
        assert_eq!(batch.source, Source::Goodreads);
        assert_eq!(batch.records.len(), 5);
        assert_eq!(batch.skipped, 1, "the row without a title");

        let dune = &batch.records[0];
        assert_eq!(dune.ext_id, "44767458");
        assert_eq!(dune.fields.title, "Dune", "series note removed");
        assert_eq!(dune.fields.creator, "Frank Herbert");
        assert_eq!(dune.fields.year, Some(1965), "original publication year");
        assert_eq!(dune.fields.status, Some(Status::Finished));
        assert_eq!(dune.fields.rating, Some(10));
        assert_eq!(
            (dune.fields.progress, dune.fields.progress_total),
            (Some(658), Some(658))
        );
        assert_eq!(dune.fields.finished_on, Some(date(2023, 3, 14)));
        assert_eq!(dune.fields.platform, "Paperback");
        assert_eq!(dune.fields.tags, ["sci-fi", "favourites"]);
        assert_eq!(
            dune.fields.notes,
            "Still the best.\n\nThe spice & the sand.\n\nLent to Sam"
        );
        assert_eq!(dune.added_on, Some(date(2022, 11, 2)));
        assert_eq!(dune.hint.as_deref(), Some("9780441013593"));
    }

    #[test]
    fn shelves_become_statuses_and_positions() {
        let batch = batch();
        let by_title = |title: &str| {
            batch
                .records
                .iter()
                .find(|record| record.fields.title == title)
                .unwrap()
        };
        let reading = by_title("Project Hail Mary");
        assert_eq!(reading.fields.status, Some(Status::InProgress));
        assert_eq!(
            reading.fields.progress, None,
            "Goodreads doesn't export the page you're on"
        );
        assert_eq!(reading.fields.rating, None, "0 means not rated");
        assert_eq!(reading.fields.creator, "Andy Weir");

        let snow_crash = by_title("Snow Crash");
        assert_eq!(snow_crash.fields.status, Some(Status::Planned));
        assert_eq!(snow_crash.queue_position, Some(2));
        assert_eq!(snow_crash.hint, None, "blank ISBN");
        assert_eq!(by_title("Piranesi").queue_position, Some(1));
        assert_eq!(by_title("Piranesi").hint.as_deref(), Some("9781635575637"));

        let silmarillion = by_title("The Silmarillion");
        assert_eq!(silmarillion.fields.status, Some(Status::Dropped));
        assert!(
            silmarillion.fields.tags.is_empty(),
            "the status shelf isn't a tag"
        );
    }

    #[test]
    fn other_csv_files_are_turned_down() {
        assert!(read(b"Title,Author\nDune,Frank Herbert\n", "books.csv").is_err());
    }

    #[test]
    fn isbns_are_cleaned_and_checked() {
        assert_eq!(isbn("=\"9780441013593\"").as_deref(), Some("9780441013593"));
        assert_eq!(isbn("=\"080442957X\"").as_deref(), Some("080442957X"));
        assert_eq!(isbn("=\"\""), None);
        assert_eq!(isbn("12345"), None);
    }
}
