# Developing Solander

## Running it

```powershell
cargo run                  # debug build, with a console window
cargo run --example demo   # sample data held in memory, away from your real library
cargo test
cargo clippy --all-targets
```

It needs Rust 1.95 or newer and the Visual Studio C++ build tools, which also compile SQLite. HTTPS uses rustls with ring, so there's no need for CMake or NASM.

The demo takes options, such as `cargo run --example demo -- --view cards --edit "Dune"`:

- `--view table|cards|posters|backlog|stats`
- `--sidebar on|off`
- `--kind book|film|show|game`
- `--search TEXT`
- `--edit TITLE`
- `--size 1280x800`
- `--covers on|off`
- `--cover-server URL`

Debug builds also read these environment variables, for testing against a local server. Release builds ignore them.

| Variable | What it does |
| --- | --- |
| `SOLANDER_COVER_SERVER` | Sends every cover and episode lookup to this address |
| `SOLANDER_STEAM_SERVER` | Does the same for Steam's API |
| `SOLANDER_DOWNLOADS` | Looks for exports in this folder instead of Downloads |
| `SOLANDER_REPO` and `SOLANDER_UPDATE_SERVER` | Checks for updates to this `owner/name`, at this address |

## Tests

Most tests sit beside the code they cover. Two are worth knowing about:

- `src/hostile_input.rs` feeds damaged and hostile files, website replies and pictures through everything that reads them. For a longer run, set `SOLANDER_ROUNDS` (the default is 150).
- `tests/windows_exe.rs` reads the finished `.exe` to check its protections are on. The options behind them are in `.cargo/config.toml` and `build.rs`. If you set `RUSTFLAGS` yourself, Cargo ignores the ones in `.cargo/config.toml`, and this test tells you.

## On GitHub

| Workflow | When | What it does |
| --- | --- | --- |
| `build.yml` | Every push and pull request | Tests everything on Windows and builds the `.exe` and installer. They're under **Artifacts** on the run's page. |
| `build.yml` | A version tag | Does the same, then publishes a release |
| `audit.yml` | When dependencies change, and weekly | Checks them for known vulnerabilities, and their licences (see `deny.toml`) |

Dependabot (`.github/dependabot.yml`) suggests updates once a week.

### Making a release

1. Change `version` in `Cargo.toml` (to `0.6.0`, say), run `cargo check` so that `Cargo.lock` follows, and commit both.
2. Tag the commit with the same version, and push the tag:

   ```powershell
   git tag v0.6.0
   git push origin v0.6.0
   ```

The release gets the installer, the `.exe`, their checksums, generated notes and, in a public repository, a signed record of how the files were built. If the tag and `Cargo.toml` disagree, the workflow stops. Copies of the app already out there notice the release within a day.

### Signing

The `.exe` and installer aren't code-signed, which is why SmartScreen warns about them. That takes a certificate issued to a verified person or organisation. For open-source projects, [SignPath Foundation](https://signpath.org) signs releases built on GitHub Actions for free, and Certum sells low-cost certificates to individuals. Either needs the project to have an open-source licence first.

## Where things are

| File | What's in it |
| --- | --- |
| `src/main.rs` | Starts the app |
| `src/app.rs` | The main window: header, filters, panels, dialogs, shortcuts, quick actions, and acting on what lookups find |
| `src/views.rs` | Table, cards, posters, backlog, sidebar, the right-click menu, empty and error screens |
| `src/editor.rs` | The detail panel, its validation and the cover controls |
| `src/import_view.rs` | The import and Steam windows |
| `src/stats_view.rs` | The stats page |
| `src/theme.rs` | The look: palette, type, icons, and the buttons and switches built on them |
| `src/widgets.rs` | Status pills, star ratings, covers, date wording |
| `src/cover_art.rs` | Cover textures, the cover picker, and which items are being looked up |
| `src/model.rs` | Media kinds, statuses and the item type |
| `src/db.rs` | SQLite storage, upgrades, undoing imports, backups |
| `src/query.rs` | Search, filtering, sorting and backlog order |
| `src/stats.rs` | Totals for the stats page |
| `src/episodes.rs` | TVmaze episode guides: what's aired and what's next |
| `src/covers/sources.rs` | Talking to Open Library, Apple, TVmaze and Steam |
| `src/covers/matching.rs` | Deciding whether a search result is the right title |
| `src/covers/http.rs` | Every request the app makes: HTTPS only, size limits, spacing, and "Stay offline" |
| `src/covers/imaging.rs` | Checking, resizing and saving cover images |
| `src/covers/worker.rs` | The background threads that do lookups and load covers |
| `src/import/goodreads.rs`, `letterboxd.rs`, `steam.rs` | Reading each source |
| `src/import/merge.rs` | Matching imports to the library and deciding what changes |
| `src/import/files.rs` | Finding exports in Downloads and telling them apart |
| `src/import/text.rs` | Tidying and limiting text and numbers from outside |
| `src/links.rs` | Which web pages the app may open |
| `src/secrets.rs` | Keeping the Steam key in Windows Credential Manager |
| `src/updates.rs` | Checking GitHub for a newer release |
| `src/export.rs` | CSV export |
| `src/platform.rs` | File locations, crash log, opening File Explorer |
| `src/icon.rs` | The app icon, drawn in code. `cargo run --example make_icon` writes `assets/icon.ico` from it. |
| `src/samples.rs` | Sample titles |
| `installer/solander.iss` | The installer, built with [Inno Setup](https://jrsoftware.org/isinfo.php) |

To change what the library stores, raise `SCHEMA_VERSION` in `src/db.rs` and add a step to `migrate`. Older libraries upgrade when they're opened, and the app refuses to open one made by a newer version rather than damage it.

All colours, sizes and fonts live in `src/theme.rs`, and a test checks that every text colour stays readable against every background.

## Ideas for next steps

- Tick off individual episodes, and episode progress from Trakt.
- A two-way book sync with Hardcover, which has an API.
- Reading goals for the year on the stats page.
