// Release builds run without the console window Windows would otherwise open.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use solander::{
    APP_NAME, TrackerApp, cover_art::CoverSetup, covers::Endpoints, db::Database, native_options,
    platform,
};

fn main() -> eframe::Result {
    #[cfg(windows)]
    ignore_planted_dlls();
    platform::install_crash_log();
    let db_path = platform::database_path();
    let db = Database::open(&db_path).map_err(|error| error.to_string());
    let covers = CoverSetup {
        dir: platform::covers_dir(&db_path),
        endpoints: cover_endpoints(),
    };
    let mut options = native_options([1180.0, 760.0]);
    options.persistence_path = Some(platform::settings_path());
    let result = eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            let prefs = TrackerApp::load_prefs(cc);
            Ok(Box::new(TrackerApp::new(
                cc,
                db,
                db_path,
                prefs,
                Some(covers),
            )))
        }),
    );
    if let Err(error) = &result {
        let _ = platform::explain_no_window(error);
    }
    result
}

/// Loads Windows' own DLLs from the Windows folder only. It would otherwise
/// look in the app's folder and the one it was started from first, so a file
/// slipped into Downloads could run as part of an app opened from there.
/// (build.rs covers the DLLs that load before this runs.)
#[cfg(windows)]
#[allow(unsafe_code)] // The app's only use of it. The library forbids it.
fn ignore_planted_dlls() {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS, SetDefaultDllDirectories,
    };
    // SAFETY: it takes a set of flags, no pointers, and may be called at any time.
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS);
    }
}

/// Debug builds can send cover lookups to a local test server instead.
fn cover_endpoints() -> Endpoints {
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("SOLANDER_COVER_SERVER") {
        return Endpoints::all_at(&base);
    }
    Endpoints::default()
}
