//! Where things live on disk, plus small OS-specific helpers.

use std::{
    env, fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

use jiff::{Timestamp, ZonedDateTime, civil::Date, tz::TimeZone};

use crate::APP_NAME;

/// What the app was called up to version 0.4.
pub(crate) const OLD_NAME: &str = "Media Tracker";

const LIBRARY: &str = "library.db";

/// `%APPDATA%\Solander\data` on Windows. The window's settings are kept here
/// too (see [`settings_path`]).
pub fn data_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let storage = |name| eframe::storage_dir(name).unwrap_or_else(|| PathBuf::from("."));
        carry_over(&storage(OLD_NAME), storage(APP_NAME))
    })
    .clone()
}

/// Moves everything from the folder the app used under its old name to the
/// new one, the first time it starts with its new name. Returns the folder
/// to use, which is still the old one if it couldn't be moved (the old
/// version is open, say), so your library never seems to have vanished.
fn carry_over(old: &Path, new: PathBuf) -> PathBuf {
    if new.join(LIBRARY).exists() || !old.join(LIBRARY).exists() {
        return new;
    }
    let moved = (|| {
        if let Some(parent) = new.parent() {
            fs::create_dir_all(parent)?;
        }
        // Only an empty folder can be in the way; anything else stays put.
        if new.exists() {
            fs::remove_dir(&new)?;
        }
        fs::rename(old, &new)
    })();
    if moved.is_err() {
        return old.to_path_buf();
    }
    if let Some(parent) = old.parent() {
        // Tidying up: this only works if nothing else is in there.
        let _ = fs::remove_dir(parent);
    }
    new
}

/// Where eframe keeps the app's settings and the window's size.
pub fn settings_path() -> PathBuf {
    data_dir().join("app.ron")
}

/// The library file. Set the `SOLANDER_DB` environment variable to use another
/// one. (`MEDIA_TRACKER_DB`, from before the app was renamed, still works.)
pub fn database_path() -> PathBuf {
    env::var_os("SOLANDER_DB")
        .or_else(|| env::var_os("MEDIA_TRACKER_DB"))
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir().join(LIBRARY))
}

/// Cover images live in a `covers` folder next to the library file.
pub fn covers_dir(database: &Path) -> PathBuf {
    database
        .parent()
        .map_or_else(data_dir, Path::to_path_buf)
        .join("covers")
}

/// Where browsers save downloads, which is where exports from Goodreads and
/// Letterboxd land. Debug builds can use `SOLANDER_DOWNLOADS` instead.
pub fn downloads_dir() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(dir) = env::var_os("SOLANDER_DOWNLOADS") {
        return PathBuf::from(dir);
    }
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Daily copies of the library sit in a `backups` folder beside it.
pub fn backups_dir(library: &Path) -> PathBuf {
    library.with_file_name("backups")
}

/// The backups in a folder (named `library-2026-12-25.db`), oldest first.
fn backups_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut backups: Vec<PathBuf> = fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("library-") && name.ends_with(".db"))
        })
        .collect();
    backups.sort();
    Ok(backups)
}

pub fn newest_backup(dir: &Path) -> Option<PathBuf> {
    backups_in(dir).ok()?.pop()
}

/// Keeps the newest `keep` backups and deletes the rest.
pub fn prune_backups(dir: &Path, keep: usize) -> io::Result<usize> {
    let backups = backups_in(dir)?;
    let surplus = backups.len().saturating_sub(keep);
    for old in &backups[..surplus] {
        fs::remove_file(old)?;
    }
    Ok(surplus)
}

/// CSV exports go to your Documents folder.
pub fn export_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn today() -> Date {
    ZonedDateTime::now().date()
}

/// The calendar date a timestamp falls on in your time zone.
pub fn local_date(timestamp: Timestamp) -> Date {
    timestamp.to_zoned_datetime(TimeZone::system()).date()
}

/// Release builds have no console window, so panics are written to
/// `crash.log` in the data folder instead of vanishing.
pub fn install_crash_log() {
    let path = data_dir().join("crash.log");
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let _ = append(
            &path,
            &format!("[{}] {info}\n{backtrace}\n\n", Timestamp::now()),
        );
        default_hook(info);
    }));
}

/// Says why the window couldn't open. There's nowhere in the app to show it,
/// so it goes in a text file, which opens in Notepad.
pub fn explain_no_window(error: &dyn fmt::Display) -> io::Result<()> {
    let path = data_dir().join("why-it-did-not-open.txt");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&path, no_window_text(error))?;
    #[cfg(windows)]
    Command::new(windows_dir().join("notepad.exe"))
        .arg(&path)
        .spawn()?;
    Ok(())
}

fn no_window_text(error: &dyn fmt::Display) -> String {
    format!(
        "{APP_NAME} couldn't open its window.\r\n\r\n\
         It draws with OpenGL, which comes with your graphics driver. Installing the \
         latest driver from NVIDIA, AMD or Intel usually fixes this. It can also happen \
         over Remote Desktop or in a virtual machine.\r\n\r\n\
         Your library is fine. It's here:\r\n{}\r\n\r\n\
         Details, if you want to report it:\r\n{error}\r\n",
        database_path().display()
    )
}

/// Adds to a log, starting it again once it's big, so an app that keeps
/// crashing can't fill the disk.
fn append(path: &Path, text: &str) -> io::Result<()> {
    const FULL: u64 = 1024 * 1024;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let full = fs::metadata(path).is_ok_and(|log| log.len() >= FULL);
    let mut options = OpenOptions::new();
    if full {
        options.write(true).truncate(true);
    } else {
        options.create(true).append(true);
    }
    options.open(path)?.write_all(text.as_bytes())
}

/// Programs that come with Windows are started by their full path from here:
/// given just a name, Windows would first run any file of that name sitting
/// in the same folder as the app.
#[cfg(windows)]
fn windows_dir() -> PathBuf {
    env::var_os("SystemRoot")
        .unwrap_or_else(|| "C:\\Windows".into())
        .into()
}

/// Opens File Explorer with `path` selected.
#[cfg(windows)]
pub fn reveal(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    let path = path.display().to_string();
    if path.contains('"') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Explorer needs exactly `/select,"C:\path"`, so bypass Rust's argument quoting.
    Command::new(windows_dir().join("explorer.exe"))
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn reveal(path: &Path) -> io::Result<()> {
    Command::new("open").arg("-R").arg(path).spawn()?;
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn reveal(path: &Path) -> io::Result<()> {
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    Command::new("xdg-open").arg(dir).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app's folders under its old and new names, with a library in the old one.
    fn renamed_app() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let old = home.path().join(OLD_NAME).join("data");
        let new = home.path().join(APP_NAME).join("data");
        fs::create_dir_all(old.join("covers")).unwrap();
        fs::write(old.join(LIBRARY), "my library").unwrap();
        fs::write(old.join("app.ron"), "my settings").unwrap();
        fs::write(old.join("covers/1-00000000.jpg"), "a cover").unwrap();
        (home, old, new)
    }

    #[test]
    fn everything_moves_to_the_new_name() {
        let (home, old, new) = renamed_app();
        assert_eq!(carry_over(&old, new.clone()), new);
        assert_eq!(fs::read_to_string(new.join(LIBRARY)).unwrap(), "my library");
        assert_eq!(
            fs::read_to_string(new.join("app.ron")).unwrap(),
            "my settings"
        );
        assert!(new.join("covers/1-00000000.jpg").exists());
        assert!(
            !home.path().join(OLD_NAME).exists(),
            "the empty folder is gone"
        );
        // Starting again changes nothing.
        assert_eq!(carry_over(&old, new.clone()), new);
        assert!(new.join(LIBRARY).exists());
    }

    #[test]
    fn a_library_under_the_new_name_is_never_replaced() {
        let (_home, old, new) = renamed_app();
        fs::create_dir_all(&new).unwrap();
        fs::write(new.join(LIBRARY), "newer").unwrap();
        assert_eq!(carry_over(&old, new.clone()), new);
        assert_eq!(fs::read_to_string(new.join(LIBRARY)).unwrap(), "newer");
        assert_eq!(fs::read_to_string(old.join(LIBRARY)).unwrap(), "my library");
    }

    #[test]
    fn the_old_folder_is_used_if_it_cannot_move() {
        let (_home, old, new) = renamed_app();
        // Something else is already there, so the move isn't safe.
        fs::create_dir_all(&new).unwrap();
        fs::write(new.join("crash.log"), "...").unwrap();
        assert_eq!(carry_over(&old, new.clone()), old);
        assert!(old.join(LIBRARY).exists());
        assert!(new.join("crash.log").exists());
    }

    #[test]
    fn new_users_start_under_the_new_name() {
        let home = tempfile::tempdir().unwrap();
        let old = home.path().join(OLD_NAME).join("data");
        let new = home.path().join(APP_NAME).join("data");
        assert_eq!(carry_over(&old, new.clone()), new);
        assert!(!new.exists(), "nothing is made until it's needed");
    }

    #[test]
    fn a_window_that_cannot_open_is_explained() {
        let text = no_window_text(&"NoGlutinConfigs");
        assert!(text.starts_with("Solander couldn't open its window."));
        assert!(text.contains("library.db"));
        assert!(text.contains("NoGlutinConfigs"));
        assert!(!text.contains("  "), "stray spaces: {text:?}");
    }

    #[test]
    fn the_crash_log_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs/crash.log");
        let entry = "x".repeat(300 * 1024);
        for _ in 0..20 {
            append(&path, &entry).unwrap();
        }
        let size = fs::metadata(&path).unwrap().len();
        assert!(size <= 1_500 * 1024, "{size}");
        append(&path, "the latest").unwrap();
        assert!(fs::read_to_string(&path).unwrap().ends_with("the latest"));
    }

    #[test]
    fn old_backups_are_pruned() {
        let dir = tempfile::tempdir().unwrap();
        for day in 1..=5 {
            std::fs::write(dir.path().join(format!("library-2026-12-0{day}.db")), "x").unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), "keep me").unwrap();
        assert_eq!(prune_backups(dir.path(), 3).unwrap(), 2);
        assert!(!dir.path().join("library-2026-12-01.db").exists());
        assert!(dir.path().join("library-2026-12-05.db").exists());
        assert_eq!(
            newest_backup(dir.path()),
            Some(dir.path().join("library-2026-12-05.db"))
        );
        assert!(dir.path().join("notes.txt").exists());
        assert_eq!(
            backups_dir(Path::new("/data/library.db")),
            Path::new("/data/backups")
        );
    }
}
