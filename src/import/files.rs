//! Finding exports in your Downloads folder, and telling which site a file is from.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::{Batch, Source, goodreads, letterboxd};

/// Bigger than any real export, smaller than anything that would hurt to read.
const MAX_EXPORT_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    pub path: PathBuf,
    pub name: String,
    pub modified: Option<SystemTime>,
}

/// The newest few exports from this site in a folder, newest first.
pub fn find_downloads(dir: &Path, source: Source) -> Vec<Download> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<Download> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !is_export_name(&name, source) {
                return None;
            }
            let metadata = entry.metadata().ok()?;
            metadata.is_file().then(|| Download {
                path: entry.path(),
                name,
                modified: metadata.modified().ok(),
            })
        })
        .collect();
    found.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    found.truncate(3);
    found
}

/// Whether a file name is the one the site gives its export, allowing for
/// the " (1)" browsers add to repeat downloads.
pub fn is_export_name(name: &str, source: Source) -> bool {
    let name = name.to_lowercase();
    match source {
        Source::Goodreads => name.starts_with("goodreads_library_export") && name.ends_with(".csv"),
        Source::Letterboxd => name.starts_with("letterboxd-") && name.ends_with(".zip"),
        Source::Steam | Source::Tvmaze => false,
    }
}

/// Whether a dropped file could be an export, going by its name.
pub fn could_be_export(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv") || ext.eq_ignore_ascii_case("zip"))
}

/// Reads one or more files dropped together. Several Letterboxd CSVs (from
/// an unzipped export) are read as one export.
pub fn read_paths(paths: &[PathBuf]) -> Result<Batch, String> {
    let mut files = Vec::new();
    for path in paths {
        let name = path.file_name().map_or_else(
            || "the file".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let size = fs::metadata(path)
            .map_err(|error| format!("Couldn't open “{name}”: {error}"))?
            .len();
        if size > MAX_EXPORT_BYTES {
            return Err(format!("“{name}” is too big to be an export."));
        }
        let bytes = fs::read(path).map_err(|error| format!("Couldn't read “{name}”: {error}"))?;
        files.push((name, bytes));
    }
    read_files(files)
}

/// Reads files given as (name, contents).
pub fn read_files(mut files: Vec<(String, Vec<u8>)>) -> Result<Batch, String> {
    if files.len() > 1 && files.iter().all(|(_, bytes)| is_letterboxd_csv(bytes)) {
        let origin = format!("{} Letterboxd files", files.len());
        return letterboxd::read_files(&files, &origin);
    }
    let Some((name, bytes)) = files.drain(..).next() else {
        return Err("No file to read.".to_owned());
    };
    if bytes.starts_with(b"PK\x03\x04") {
        return letterboxd::read_zip(&bytes, &name);
    }
    let headers = header_row(&bytes);
    if goodreads::is_export(&headers) {
        goodreads::read(&bytes, &name)
    } else if letterboxd::is_export(&headers) {
        letterboxd::read_files(&[(name.clone(), bytes)], &name)
    } else {
        Err(format!("“{name}” isn't a Goodreads or Letterboxd export."))
    }
}

fn is_letterboxd_csv(bytes: &[u8]) -> bool {
    letterboxd::is_export(&header_row(bytes))
}

fn header_row(bytes: &[u8]) -> Vec<String> {
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
    reader.headers().map_or_else(
        |_| Vec::new(),
        |headers| {
            headers
                .iter()
                .map(|header| header.trim_start_matches('\u{feff}').trim().to_owned())
                .collect()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{goodreads, letterboxd};

    #[test]
    fn recognises_each_sites_files() {
        let goodreads = read_files(vec![(
            "goodreads_library_export.csv".into(),
            goodreads::tests::EXPORT.as_bytes().to_vec(),
        )])
        .unwrap();
        assert_eq!(goodreads.source, Source::Goodreads);

        let zip = read_files(vec![(
            "letterboxd-finn.zip".into(),
            letterboxd::tests::export_zip(),
        )])
        .unwrap();
        assert_eq!((zip.source, zip.records.len()), (Source::Letterboxd, 5));

        let unzipped = read_files(vec![
            (
                "watched.csv".into(),
                letterboxd::tests::WATCHED.as_bytes().to_vec(),
            ),
            (
                "watchlist.csv".into(),
                letterboxd::tests::WATCHLIST.as_bytes().to_vec(),
            ),
        ])
        .unwrap();
        assert_eq!(
            (unzipped.records.len(), unzipped.origin.as_str()),
            (5, "2 Letterboxd files")
        );

        assert!(
            read_files(vec![(
                "budget.csv".into(),
                b"Month,Spent\nMay,10\n".to_vec()
            )])
            .is_err()
        );
    }

    #[test]
    fn finds_the_newest_exports_in_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "goodreads_library_export.csv",
            "goodreads_library_export (1).csv",
            "letterboxd-finn-2026-12-25-01-23-utc.zip",
            "holiday.jpg",
        ] {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        let found = find_downloads(dir.path(), Source::Goodreads);
        assert_eq!(found.len(), 2);
        assert_eq!(find_downloads(dir.path(), Source::Letterboxd).len(), 1);
        assert!(find_downloads(&dir.path().join("missing"), Source::Goodreads).is_empty());
        assert!(could_be_export(Path::new("C:/Downloads/Export.ZIP")));
        assert!(!could_be_export(Path::new("cover.png")));
    }
}
