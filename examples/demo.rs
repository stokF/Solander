//! Opens the app with sample data held in memory, without touching your real library.
//!
//! ```text
//! cargo run --example demo
//! cargo run --example demo -- --view cards --edit "Dune"
//! ```
//!
//! Covers are looked up for real (cached in a temporary folder) unless you pass
//! `--covers off`; `--cover-server URL` sends every lookup to a test server instead.
//!
//! Options: `--view table|cards|posters|backlog`, `--sidebar on|off`, `--covers on|off`,
//! `--cover-server URL`, `--kind book|film|show|game`,
//! `--search TEXT`, `--edit TITLE`, `--size 1280x800`.

use solander::{
    Prefs, TrackerApp, ViewMode, cover_art::CoverSetup, covers::Endpoints, db::Database,
    model::MediaKind, native_options, platform, samples,
};

fn main() -> eframe::Result {
    let mut prefs = Prefs::default();
    let mut edit = None;
    let mut size = [1280.0, 800.0];
    let mut covers = true;
    let mut cover_server: Option<String> = None;

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().unwrap_or_default();
        match flag.as_str() {
            "--view" if value == "cards" => prefs.view = ViewMode::Cards,
            "--view" if value == "posters" => prefs.view = ViewMode::Posters,
            "--view" if value == "backlog" => prefs.view = ViewMode::Backlog,
            "--view" if value == "stats" => prefs.view = ViewMode::Stats,
            "--view" => prefs.view = ViewMode::Table,
            "--sidebar" => prefs.sidebar = value != "off",
            "--covers" => covers = value != "off",
            "--cover-server" => cover_server = Some(value),
            "--kind" => prefs.filter.kind = MediaKind::from_key(&value),
            "--search" => prefs.filter.search = value,
            "--edit" => edit = Some(value),
            "--size" => {
                if let Some((width, height)) = value.split_once('x')
                    && let (Ok(width), Ok(height)) = (width.parse(), height.parse())
                {
                    size = [width, height];
                }
            }
            other => eprintln!("Ignoring unknown option {other}"),
        }
    }

    let db = Database::open_in_memory()
        .and_then(|db| {
            let mut items = samples::sample_items(platform::today());
            db.insert_all(&mut items)?;
            Ok(db)
        })
        .map_err(|error| error.to_string());

    let covers = covers.then(|| CoverSetup {
        dir: std::env::temp_dir().join("solander-demo-covers"),
        endpoints: cover_server
            .as_deref()
            .map_or_else(Endpoints::default, Endpoints::all_at),
    });

    let mut options = native_options(size);
    options.persist_window = false;
    eframe::run_native(
        "Solander demo",
        options,
        Box::new(move |cc| {
            let mut app = TrackerApp::new(cc, db, "Sample data (in memory)".into(), prefs, covers);
            if let Some(title) = edit {
                app.open_titled(&title);
            }
            Ok(Box::new(app))
        }),
    )
}
