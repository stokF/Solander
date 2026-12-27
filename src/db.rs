//! SQLite storage, versioned with `PRAGMA user_version`: an `items` table for
//! the library, and a `links` table tying imported items to where they came from.

use std::{fmt, path::Path, time::Duration};

use jiff::{Timestamp, civil::Date};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, config::DbConfig, params};

use crate::{
    APP_NAME,
    covers::imaging,
    import::{
        Fields, Link, Source,
        merge::{Change, Plan},
    },
    model::{Cover, Item, MediaKind, Status},
};

/// Bump this and add a step to [`Database::migrate`] whenever the schema changes.
const SCHEMA_VERSION: i32 = 6;

const SELECT_ITEMS: &str = "SELECT id, kind, title, creator, year, status, rating, progress, \
     progress_total, platform, tags, started_on, finished_on, notes, created_at, updated_at, \
     cover_file, cover_source, cover_url, cover_locked, cover_checked_at, backlog_rank, \
     previous_finishes FROM items ORDER BY id";

#[derive(Debug)]
pub enum DbError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    /// The file was written by a newer version of the app.
    TooNew(i32),
    /// The file isn't a library, or part of it can't be read. Holds SQLite's
    /// account of it, which only helps somebody looking into it.
    Damaged(String),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Sqlite(error) => write!(f, "{error}"),
            Self::TooNew(version) => write!(
                f,
                "this library was made by a newer version of {APP_NAME} (schema {version}), \
                 so update the app to open it"
            ),
            Self::Damaged(_) => write!(f, "the library file is damaged"),
        }
    }
}

impl std::error::Error for DbError {}

impl From<std::io::Error> for DbError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for DbError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
                Self::Damaged(error.to_string())
            }
            _ => Self::Sqlite(error),
        }
    }
}

pub type Result<T> = std::result::Result<T, DbError>;

pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens (or creates) the library file, creating its folder if needed.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // If a second copy of the app has the file open, wait briefly rather than failing.
        conn.busy_timeout(Duration::from_secs(3))?;
        guard(&conn)?;
        let db = Self { conn };
        db.check()?;
        db.migrate()?;
        // The highest item id handed out this session (see `insert`). Temp
        // tables live only as long as the connection, outside the file.
        db.conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS id_mark (last INTEGER NOT NULL);
             INSERT INTO temp.id_mark (last) SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM temp.id_mark);",
        )?;
        Ok(db)
    }

    /// Reads through the file for damage, so a broken library is noticed as
    /// it opens, not once a save has made things worse.
    fn check(&self) -> Result<()> {
        let verdict: String = self
            .conn
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if verdict == "ok" {
            Ok(())
        } else {
            Err(DbError::Damaged(verdict))
        }
    }

    pub fn schema_version(&self) -> Result<i32> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    fn migrate(&self) -> Result<()> {
        let version = self.schema_version()?;
        if version > SCHEMA_VERSION {
            return Err(DbError::TooNew(version));
        }
        if version < 1 {
            self.conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS items (
                     id             INTEGER PRIMARY KEY,
                     kind           TEXT NOT NULL,
                     title          TEXT NOT NULL,
                     creator        TEXT NOT NULL DEFAULT '',
                     year           INTEGER,
                     status         TEXT NOT NULL,
                     rating         INTEGER CHECK (rating BETWEEN 1 AND 10),
                     progress       INTEGER CHECK (progress >= 0),
                     progress_total INTEGER CHECK (progress_total >= 0),
                     platform       TEXT NOT NULL DEFAULT '',
                     tags           TEXT NOT NULL DEFAULT '',
                     started_on     TEXT,
                     finished_on    TEXT,
                     notes          TEXT NOT NULL DEFAULT '',
                     created_at     TEXT NOT NULL,
                     updated_at     TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS items_kind_status ON items (kind, status);
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        if version < 2 {
            // Version 2: cover images.
            self.conn.execute_batch(
                "BEGIN;
                 ALTER TABLE items ADD COLUMN cover_file TEXT;
                 ALTER TABLE items ADD COLUMN cover_source TEXT;
                 ALTER TABLE items ADD COLUMN cover_url TEXT;
                 ALTER TABLE items ADD COLUMN cover_locked INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE items ADD COLUMN cover_checked_at TEXT;
                 PRAGMA user_version = 2;
                 COMMIT;",
            )?;
        }
        if version < 3 {
            // Version 3: backlog order. Existing plans line up oldest first.
            self.conn.execute_batch(&format!(
                "BEGIN;
                 ALTER TABLE items ADD COLUMN backlog_rank INTEGER;
                 UPDATE items SET backlog_rank = (
                     SELECT COUNT(*) FROM items AS earlier
                     WHERE earlier.kind = items.kind AND earlier.status = '{planned}'
                       AND (earlier.created_at < items.created_at
                            OR (earlier.created_at = items.created_at AND earlier.id <= items.id))
                 )
                 WHERE status = '{planned}';
                 PRAGMA user_version = 3;
                 COMMIT;",
                planned = Status::Planned.key(),
            ))?;
        }
        if version < 4 {
            // Version 4: links to Goodreads, Letterboxd and Steam. `item_id` is
            // cleared rather than the row removed when you delete the item, so
            // the next import knows to leave it out. `snapshot` holds what the
            // last import brought in, as JSON.
            self.conn.execute_batch(
                "BEGIN;
                 CREATE TABLE links (
                     source    TEXT NOT NULL,
                     ext_id    TEXT NOT NULL,
                     item_id   INTEGER,
                     snapshot  TEXT NOT NULL,
                     hint      TEXT,
                     synced_at TEXT NOT NULL,
                     PRIMARY KEY (source, ext_id)
                 );
                 CREATE INDEX links_item ON links (item_id);
                 PRAGMA user_version = 4;
                 COMMIT;",
            )?;
        }
        if version < 5 {
            // Version 5: earlier finish dates (rereads and rewatches), as
            // comma-separated ISO dates, oldest first.
            self.conn.execute_batch(
                "BEGIN;
                 ALTER TABLE items ADD COLUMN previous_finishes TEXT NOT NULL DEFAULT '';
                 PRAGMA user_version = 5;
                 COMMIT;",
            )?;
        }
        if version < 6 {
            // Version 6: no change to the tables. What you delete is now wiped
            // from the file (see `guard`), and writing an older file out
            // afresh wipes what was deleted before that. If it can't be done
            // now (the disk is full, say), it's tried again next time.
            if version == 0 || self.conn.execute_batch("VACUUM").is_ok() {
                self.conn.execute_batch("PRAGMA user_version = 6")?;
            }
        }
        Ok(())
    }

    pub fn items(&self) -> Result<Vec<Item>> {
        let mut statement = self.conn.prepare(SELECT_ITEMS)?;
        let items = statement
            .query_map([], read_item)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(items)
    }

    /// Inserts a new item or updates an existing one, stamping the times.
    /// Updates leave the cover alone; that's [`Database::set_cover`]'s job, so a
    /// cover that arrives while you're editing isn't lost when you save.
    pub fn save(&self, item: &mut Item) -> Result<()> {
        let now = Timestamp::now();
        item.updated_at = now;
        item.backlog_rank = backlog_rank_after_save(&self.conn, item)?;
        match item.id {
            None => {
                item.created_at = now;
                insert(&self.conn, item)?;
            }
            Some(id) => update(&self.conn, id, item)?,
        }
        Ok(())
    }

    /// Inserts new items exactly as given, keeping their timestamps.
    /// Used for sample data and imports.
    pub fn insert_all(&self, items: &mut [Item]) -> Result<()> {
        let transaction = self.conn.unchecked_transaction()?;
        for item in items.iter_mut() {
            if item.backlog_rank.is_none() {
                item.backlog_rank = backlog_rank_after_save(&transaction, item)?;
            }
            insert(&transaction, item)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Records an item's cover. Doesn't touch `updated_at`: a cover arriving
    /// shouldn't move the item to the top of "Recently updated".
    pub fn set_cover(
        &self,
        id: i64,
        cover: Option<&Cover>,
        locked: bool,
        checked_at: Option<Timestamp>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE items SET cover_file = ?1, cover_source = ?2, cover_url = ?3,
                 cover_locked = ?4, cover_checked_at = ?5
             WHERE id = ?6",
            params![
                cover.map(|c| c.file.as_str()),
                cover.map(|c| c.source.as_str()),
                cover.and_then(|c| c.url.as_deref()),
                locked,
                checked_at.map(|t| t.to_string()),
                id,
            ],
        )?;
        Ok(())
    }

    /// Notes that a lookup ran (found or not), so it isn't repeated too soon.
    pub fn set_cover_checked(&self, id: i64, checked_at: Option<Timestamp>) -> Result<()> {
        self.conn.execute(
            "UPDATE items SET cover_checked_at = ?1 WHERE id = ?2",
            params![checked_at.map(|t| t.to_string()), id],
        )?;
        Ok(())
    }

    /// Puts a kind's backlog in the given order: the first id becomes number 1.
    /// Ids that aren't planned items of that kind are left alone. Doesn't
    /// touch `updated_at`: reordering plans isn't editing them.
    pub fn reorder_backlog(&self, kind: MediaKind, ids: &[i64]) -> Result<()> {
        let transaction = self.conn.unchecked_transaction()?;
        for (position, id) in ids.iter().enumerate() {
            transaction.execute(
                "UPDATE items SET backlog_rank = ?1 WHERE id = ?2 AND kind = ?3 AND status = ?4",
                params![position as i64 + 1, id, kind.key(), Status::Planned.key()],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Deletes an item. If it was imported, its link stays (without the
    /// item) so importing again doesn't bring it back.
    pub fn delete(&self, id: i64) -> Result<()> {
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute("UPDATE links SET item_id = NULL WHERE item_id = ?1", [id])?;
        transaction.execute("DELETE FROM items WHERE id = ?1", [id])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn links(&self) -> Result<Vec<Link>> {
        let mut statement = self.conn.prepare(
            "SELECT source, ext_id, item_id, snapshot, hint, synced_at FROM links ORDER BY rowid",
        )?;
        let links = statement
            .query_map([], |row| {
                let source: String = row.get(0)?;
                let snapshot: String = row.get(3)?;
                Ok((
                    Source::from_key(&source),
                    Link {
                        source: Source::Goodreads,
                        ext_id: row.get(1)?,
                        item_id: row.get(2)?,
                        // A snapshot that can't be read only means the next
                        // import treats the item as matched for the first time.
                        snapshot: serde_json::from_str(&snapshot).unwrap_or_default(),
                        hint: row.get(4)?,
                        synced_at: parse_timestamp(&row.get::<_, String>(5)?),
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // Links from sources this version doesn't know are left alone.
        Ok(links
            .into_iter()
            .filter_map(|(source, link)| {
                Some(Link {
                    source: source?,
                    ..link
                })
            })
            .collect())
    }

    /// Carries out an import plan in one go, returning the items it added or
    /// changed as saved, and what it takes to undo it. Every step records or
    /// refreshes its link, so the next import knows what this one brought in.
    pub fn apply_plan(&self, source: Source, plan: &Plan) -> Result<(Vec<Item>, Undo)> {
        let transaction = self.conn.unchecked_transaction()?;
        let now = Timestamp::now();
        let mut saved = Vec::new();
        let mut undo = Undo::default();
        for step in &plan.steps {
            let item_id = match &step.change {
                Change::Add(item) => {
                    let mut item = item.clone();
                    item.id = None;
                    item.updated_at = now;
                    item.backlog_rank = backlog_rank_after_save(&transaction, &item)?;
                    insert(&transaction, &mut item)?;
                    undo.added.extend(item.id);
                    let id = item.id;
                    saved.push(item);
                    id
                }
                Change::Update { before, after } => {
                    let mut item = after.clone();
                    let Some(id) = item.id else {
                        continue;
                    };
                    item.updated_at = now;
                    item.backlog_rank = backlog_rank_after_save(&transaction, &item)?;
                    update(&transaction, id, &item)?;
                    undo.changed.push(before.clone());
                    saved.push(item);
                    Some(id)
                }
                Change::Same(id) => Some(*id),
                Change::Deleted => continue,
            };
            let previous = read_link(&transaction, source, &step.ext_id)?;
            undo.links.push((step.ext_id.clone(), previous));
            write_link(
                &transaction,
                source,
                &step.ext_id,
                item_id,
                &step.snapshot,
                step.hint.as_deref(),
                now,
            )?;
        }
        transaction.commit()?;
        undo.source = Some(source);
        Ok((saved, undo))
    }

    /// Puts the library back as it was before an import: what it added is
    /// removed, what it changed is changed back, and its links are as they were.
    pub fn undo_import(&self, undo: &Undo) -> Result<()> {
        let Some(source) = undo.source else {
            return Ok(());
        };
        let transaction = self.conn.unchecked_transaction()?;
        for id in &undo.added {
            transaction.execute("DELETE FROM items WHERE id = ?1", [id])?;
        }
        for item in &undo.changed {
            if let Some(id) = item.id {
                // It may have been deleted since; then there's nothing to restore.
                match update(&transaction, id, item) {
                    Ok(()) | Err(rusqlite::Error::QueryReturnedNoRows) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        for (ext_id, previous) in undo.links.iter().rev() {
            match previous {
                Some(link) => {
                    let snapshot = serde_json::to_string(&link.snapshot)
                        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
                    transaction.execute(
                        "UPDATE links SET item_id = ?3, snapshot = ?4, hint = ?5, synced_at = ?6
                         WHERE source = ?1 AND ext_id = ?2",
                        params![
                            source.key(),
                            ext_id,
                            link.item_id,
                            snapshot,
                            link.hint,
                            link.synced_at.to_string()
                        ],
                    )?;
                }
                None => {
                    transaction.execute(
                        "DELETE FROM links WHERE source = ?1 AND ext_id = ?2",
                        params![source.key(), ext_id],
                    )?;
                }
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Copies the whole library to `path`, which mustn't exist yet.
    pub fn back_up_to(&self, path: &Path) -> Result<()> {
        self.conn
            .execute("VACUUM INTO ?1", [path.to_string_lossy().as_ref()])?;
        Ok(())
    }
}

impl Database {
    /// Saves details filled in from a cover match. Unlike [`Database::save`]
    /// this leaves the "updated" time alone: you didn't change anything.
    pub fn save_details(&self, item: &Item) -> Result<()> {
        let Some(id) = item.id else {
            return Ok(());
        };
        self.conn.execute(
            "UPDATE items SET creator = ?1, year = ?2, progress_total = ?3 WHERE id = ?4",
            params![item.creator, item.year, item.progress_total, id],
        )?;
        Ok(())
    }

    /// Links an item to a record somewhere else, replacing any other link
    /// it had to that source.
    pub fn link_item(
        &self,
        source: Source,
        ext_id: &str,
        item_id: i64,
        snapshot: &Fields,
    ) -> Result<()> {
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM links WHERE source = ?1 AND item_id = ?2 AND ext_id <> ?3",
            params![source.key(), item_id, ext_id],
        )?;
        write_link(
            &transaction,
            source,
            ext_id,
            Some(item_id),
            snapshot,
            None,
            Timestamp::now(),
        )?;
        transaction.commit()?;
        Ok(())
    }
}

/// Settings from SQLite's advice on files you can't vouch for
/// (<https://sqlite.org/security.html>), as a library might be one somebody
/// sent you. Such files can hold triggers and views, small programs that run
/// when the tables are used. This app makes neither, so they're switched off.
fn guard(conn: &Connection) -> rusqlite::Result<()> {
    for (setting, on) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false),
    ] {
        conn.set_db_config(setting, on)?;
    }
    // SQLite otherwise leaves deleted text in the file until something
    // happens to overwrite it: `secure_delete` wipes it straight away. And
    // working copies stay in memory, not in the temporary folder.
    conn.execute_batch(
        "PRAGMA cell_size_check = ON;
         PRAGMA mmap_size = 0;
         PRAGMA secure_delete = ON;
         PRAGMA temp_store = MEMORY;",
    )
}

/// What it takes to undo an import.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Undo {
    source: Option<Source>,
    /// Items it added.
    added: Vec<i64>,
    /// Items it changed, as they were.
    changed: Vec<Item>,
    /// Each link it wrote, as it was before (`None` if there wasn't one).
    links: Vec<(String, Option<Link>)>,
}

impl Undo {
    pub fn added(&self) -> &[i64] {
        &self.added
    }

    /// Whether undoing would change anything you'd see.
    pub fn changes_anything(&self) -> bool {
        !self.added.is_empty() || !self.changed.is_empty()
    }
}

fn read_link(conn: &Connection, source: Source, ext_id: &str) -> rusqlite::Result<Option<Link>> {
    conn.query_row(
        "SELECT item_id, snapshot, hint, synced_at FROM links WHERE source = ?1 AND ext_id = ?2",
        params![source.key(), ext_id],
        |row| {
            let snapshot: String = row.get(1)?;
            Ok(Link {
                source,
                ext_id: ext_id.to_owned(),
                item_id: row.get(0)?,
                snapshot: serde_json::from_str(&snapshot).unwrap_or_default(),
                hint: row.get(2)?,
                synced_at: parse_timestamp(&row.get::<_, String>(3)?),
            })
        },
    )
    .optional()
}

fn write_link(
    conn: &Connection,
    source: Source,
    ext_id: &str,
    item_id: Option<i64>,
    snapshot: &Fields,
    hint: Option<&str>,
    synced_at: Timestamp,
) -> rusqlite::Result<()> {
    let snapshot = serde_json::to_string(snapshot)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
    conn.execute(
        "INSERT INTO links (source, ext_id, item_id, snapshot, hint, synced_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (source, ext_id) DO UPDATE SET
             item_id = excluded.item_id,
             snapshot = excluded.snapshot,
             hint = COALESCE(excluded.hint, links.hint),
             synced_at = excluded.synced_at",
        params![
            source.key(),
            ext_id,
            item_id,
            snapshot,
            hint,
            synced_at.to_string()
        ],
    )?;
    Ok(())
}

/// Writes an item's own fields. Covers are left alone (that's
/// [`Database::set_cover`]'s job), so one that arrives while you're editing
/// isn't lost when you save.
fn update(conn: &Connection, id: i64, item: &Item) -> rusqlite::Result<()> {
    let changed = conn.execute(
        "UPDATE items SET kind = ?1, title = ?2, creator = ?3, year = ?4, status = ?5,
             rating = ?6, progress = ?7, progress_total = ?8, platform = ?9, tags = ?10,
             started_on = ?11, finished_on = ?12, notes = ?13, updated_at = ?14,
             backlog_rank = ?16, previous_finishes = ?17
         WHERE id = ?15",
        params![
            item.kind.key(),
            item.title,
            item.creator,
            item.year,
            item.status.key(),
            item.rating,
            item.progress,
            item.progress_total,
            item.platform,
            item.tags,
            item.started_on.map(|date| date.to_string()),
            item.finished_on.map(|date| date.to_string()),
            item.notes,
            item.updated_at.to_string(),
            id,
            item.backlog_rank,
            dates_text(&item.previous_finishes),
        ],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

/// Where an item belongs in its kind's backlog once saved: where it already
/// is, if it was planned and the same kind before; at the end, if it has just
/// become planned or changed kind; nowhere, if it isn't planned.
fn backlog_rank_after_save(conn: &Connection, item: &Item) -> rusqlite::Result<Option<i64>> {
    if item.status != Status::Planned {
        return Ok(None);
    }
    if let Some(id) = item.id {
        let stored: Option<(String, String, Option<i64>)> = conn
            .query_row(
                "SELECT kind, status, backlog_rank FROM items WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((kind, status, Some(rank))) = stored
            && kind == item.kind.key()
            && status == Status::Planned.key()
        {
            return Ok(Some(rank));
        }
    }
    let last: Option<i64> = conn.query_row(
        "SELECT MAX(backlog_rank) FROM items WHERE kind = ?1 AND status = ?2 AND id IS NOT ?3",
        params![item.kind.key(), Status::Planned.key(), item.id],
        |row| row.get(0),
    )?;
    Ok(Some(last.unwrap_or(0).saturating_add(1)))
}

fn insert(conn: &Connection, item: &mut Item) -> rusqlite::Result<()> {
    // SQLite would give a new item the id of the newest one deleted, as an
    // undone import's are. A cover lookup or episode guide still on its way
    // for the deleted item would then land on the new one, so ids are never
    // handed out twice in a session.
    let id: i64 = conn.query_row(
        "SELECT MAX(IFNULL((SELECT MAX(id) FROM items), 0),
                    IFNULL((SELECT MAX(last) FROM temp.id_mark), 0)) + 1",
        [],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO items (kind, title, creator, year, status, rating, progress, progress_total,
             platform, tags, started_on, finished_on, notes, created_at, updated_at,
             cover_file, cover_source, cover_url, cover_locked, cover_checked_at, backlog_rank,
             previous_finishes, id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
             ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
        params![
            item.kind.key(),
            item.title,
            item.creator,
            item.year,
            item.status.key(),
            item.rating,
            item.progress,
            item.progress_total,
            item.platform,
            item.tags,
            item.started_on.map(|date| date.to_string()),
            item.finished_on.map(|date| date.to_string()),
            item.notes,
            item.created_at.to_string(),
            item.updated_at.to_string(),
            item.cover.as_ref().map(|c| c.file.as_str()),
            item.cover.as_ref().map(|c| c.source.as_str()),
            item.cover.as_ref().and_then(|c| c.url.as_deref()),
            item.cover_locked,
            item.cover_checked_at.map(|t| t.to_string()),
            item.backlog_rank,
            dates_text(&item.previous_finishes),
            id,
        ],
    )?;
    conn.execute("UPDATE temp.id_mark SET last = ?1", [id])?;
    item.id = Some(id);
    Ok(())
}

fn read_item(row: &Row<'_>) -> rusqlite::Result<Item> {
    let kind: String = row.get("kind")?;
    let status: String = row.get("status")?;
    Ok(Item {
        id: Some(row.get("id")?),
        kind: MediaKind::from_key(&kind).ok_or_else(|| bad_value("kind", &kind))?,
        title: row.get("title")?,
        creator: row.get("creator")?,
        year: row.get("year")?,
        status: Status::from_key(&status).ok_or_else(|| bad_value("status", &status))?,
        rating: row
            .get::<_, Option<u8>>("rating")?
            .filter(|rating| (1..=10).contains(rating)),
        progress: row.get("progress")?,
        progress_total: row.get("progress_total")?,
        platform: row.get("platform")?,
        tags: row.get("tags")?,
        started_on: parse_date(row.get("started_on")?),
        finished_on: parse_date(row.get("finished_on")?),
        notes: row.get("notes")?,
        created_at: parse_timestamp(&row.get::<_, String>("created_at")?),
        updated_at: parse_timestamp(&row.get::<_, String>("updated_at")?),
        cover: read_cover(row)?,
        cover_locked: row.get("cover_locked")?,
        cover_checked_at: row
            .get::<_, Option<String>>("cover_checked_at")?
            .map(|text| parse_timestamp(&text)),
        backlog_rank: row.get("backlog_rank")?,
        previous_finishes: row
            .get::<_, String>("previous_finishes")?
            .split(',')
            .filter_map(|day| day.trim().parse().ok())
            .collect(),
    })
}

/// Dates as "2024-03-09,2025-02-14".
fn dates_text(days: &[Date]) -> String {
    days.iter()
        .map(Date::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// A cover is only trusted if its file name is one this app would have made.
fn read_cover(row: &Row<'_>) -> rusqlite::Result<Option<Cover>> {
    let file: Option<String> = row.get("cover_file")?;
    let source: Option<String> = row.get("cover_source")?;
    Ok(match (file, source) {
        (Some(file), Some(source)) if imaging::is_cover_file_name(&file) => Some(Cover {
            file,
            source,
            url: row.get("cover_url")?,
        }),
        _ => None,
    })
}

fn bad_value(column: &str, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        format!("unknown {column} {value:?}").into(),
    )
}

fn parse_date(value: Option<String>) -> Option<Date> {
    value?.parse().ok()
}

fn parse_timestamp(value: &str) -> Timestamp {
    value.parse().unwrap_or(Timestamp::UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Item {
        let mut item = Item::new(MediaKind::Book, "Dune");
        item.creator = "Frank Herbert".into();
        item.year = Some(1965);
        item.status = Status::InProgress;
        item.rating = Some(9);
        item.progress = Some(212);
        item.progress_total = Some(617);
        item.platform = "Paperback".into();
        item.tags = "sci-fi, classic".into();
        item.started_on = Some(jiff::civil::date(2026, 12, 1));
        item.notes = "Spice must flow.\nSecond line, with a comma.".into();
        item
    }

    #[test]
    fn save_then_load_round_trips_every_field() {
        let db = Database::open_in_memory().unwrap();
        let mut item = sample();
        db.save(&mut item).unwrap();
        assert!(item.id.is_some());

        let loaded = db.items().unwrap();
        assert_eq!(loaded, vec![item]);
    }

    #[test]
    fn save_updates_existing_items() {
        let db = Database::open_in_memory().unwrap();
        let mut item = sample();
        db.save(&mut item).unwrap();
        let created = item.created_at;

        item.status = Status::Finished;
        item.finished_on = Some(jiff::civil::date(2026, 12, 19));
        db.save(&mut item).unwrap();

        let loaded = db.items().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].status, Status::Finished);
        assert_eq!(loaded[0].created_at, created);
        assert!(loaded[0].updated_at >= created);
    }

    #[test]
    fn delete_removes_the_item() {
        let db = Database::open_in_memory().unwrap();
        let mut keep = sample();
        let mut gone = Item::new(MediaKind::Game, "Elden Ring");
        db.save(&mut keep).unwrap();
        db.save(&mut gone).unwrap();

        db.delete(gone.id.unwrap()).unwrap();
        let titles: Vec<_> = db.items().unwrap().into_iter().map(|i| i.title).collect();
        assert_eq!(titles, ["Dune"]);
    }

    #[test]
    fn updating_a_missing_item_is_an_error() {
        let db = Database::open_in_memory().unwrap();
        let mut item = sample();
        item.id = Some(42);
        assert!(db.save(&mut item).is_err());
    }

    #[test]
    fn insert_all_keeps_timestamps() {
        let db = Database::open_in_memory().unwrap();
        let mut items = vec![sample(), Item::new(MediaKind::Film, "Arrival")];
        items[0].created_at = Timestamp::UNIX_EPOCH;
        db.insert_all(&mut items).unwrap();
        let loaded = db.items().unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].created_at, Timestamp::UNIX_EPOCH);
    }

    #[test]
    fn reopening_a_file_keeps_data_and_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("library.db");
        {
            let db = Database::open(&path).unwrap();
            db.save(&mut sample()).unwrap();
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(db.items().unwrap().len(), 1);
    }

    #[test]
    fn refuses_files_from_a_newer_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch("PRAGMA user_version = 99;")
            .unwrap();
        assert!(matches!(Database::open(&path), Err(DbError::TooNew(99))));
    }

    #[test]
    fn upgrades_a_version_1_library_without_losing_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE items (
                 id INTEGER PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL,
                 creator TEXT NOT NULL DEFAULT '', year INTEGER, status TEXT NOT NULL,
                 rating INTEGER, progress INTEGER, progress_total INTEGER,
                 platform TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '',
                 started_on TEXT, finished_on TEXT, notes TEXT NOT NULL DEFAULT '',
                 created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
             INSERT INTO items (kind, title, status, created_at, updated_at)
                 VALUES ('book', 'Dune', 'planned', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
             PRAGMA user_version = 1;",
        )
        .unwrap();
        drop(old);

        let db = Database::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let items = db.items().unwrap();
        assert_eq!(items[0].title, "Dune");
        assert_eq!(items[0].cover, None);
        assert!(!items[0].cover_locked);
        assert_eq!(items[0].backlog_rank, Some(1));
    }

    fn plan(db: &Database, kind: MediaKind, title: &str) -> Item {
        let mut item = Item::new(kind, title);
        db.save(&mut item).unwrap();
        item
    }

    fn rank_of(db: &Database, id: Option<i64>) -> Option<i64> {
        db.items()
            .unwrap()
            .into_iter()
            .find(|item| item.id == id)
            .unwrap()
            .backlog_rank
    }

    #[test]
    fn new_plans_join_the_end_of_their_own_kinds_backlog() {
        let db = Database::open_in_memory().unwrap();
        let first = plan(&db, MediaKind::Book, "Piranesi");
        let film = plan(&db, MediaKind::Film, "Perfect Days");
        let second = plan(&db, MediaKind::Book, "Snow Crash");
        let mut started = Item::new(MediaKind::Book, "Dune");
        started.status = Status::InProgress;
        db.save(&mut started).unwrap();
        assert_eq!(
            (first.backlog_rank, second.backlog_rank),
            (Some(1), Some(2))
        );
        assert_eq!(film.backlog_rank, Some(1));
        assert_eq!(started.backlog_rank, None);
        assert_eq!(
            rank_of(&db, second.id),
            Some(2),
            "stored, not just returned"
        );
    }

    #[test]
    fn editing_a_plan_keeps_its_place_and_starting_it_takes_it_out() {
        let db = Database::open_in_memory().unwrap();
        let mut first = plan(&db, MediaKind::Game, "Tunic");
        plan(&db, MediaKind::Game, "Pentiment");
        first.notes = "Get the manual pages".into();
        db.save(&mut first).unwrap();
        assert_eq!(first.backlog_rank, Some(1));

        first.status = Status::InProgress;
        db.save(&mut first).unwrap();
        assert_eq!(rank_of(&db, first.id), None);

        // Planned again: back of the queue.
        first.status = Status::Planned;
        db.save(&mut first).unwrap();
        assert_eq!(first.backlog_rank, Some(3));
    }

    #[test]
    fn changing_kind_moves_a_plan_to_the_end_of_the_new_backlog() {
        let db = Database::open_in_memory().unwrap();
        plan(&db, MediaKind::Show, "Silo");
        plan(&db, MediaKind::Show, "The Expanse");
        let mut misfiled = plan(&db, MediaKind::Film, "Shogun");
        assert_eq!(misfiled.backlog_rank, Some(1));
        misfiled.kind = MediaKind::Show;
        db.save(&mut misfiled).unwrap();
        assert_eq!(misfiled.backlog_rank, Some(3));
    }

    #[test]
    fn reordering_sets_the_order_without_touching_anything_else() {
        let db = Database::open_in_memory().unwrap();
        let a = plan(&db, MediaKind::Book, "Piranesi");
        let b = plan(&db, MediaKind::Book, "Snow Crash");
        let c = plan(&db, MediaKind::Book, "The Left Hand of Darkness");
        let film = plan(&db, MediaKind::Film, "Ex Machina");
        let mut reading = Item::new(MediaKind::Book, "Dune");
        reading.status = Status::InProgress;
        db.save(&mut reading).unwrap();

        let ids = [c.id, a.id, film.id, reading.id, b.id].map(Option::unwrap);
        db.reorder_backlog(MediaKind::Book, &ids).unwrap();
        assert_eq!(rank_of(&db, c.id), Some(1));
        assert_eq!(rank_of(&db, a.id), Some(2));
        assert_eq!(rank_of(&db, b.id), Some(5));
        assert_eq!(
            rank_of(&db, film.id),
            Some(1),
            "another kind's backlog is left alone"
        );
        assert_eq!(
            rank_of(&db, reading.id),
            None,
            "only planned items are ranked"
        );
        let stored = db.items().unwrap();
        let stored_c = stored.iter().find(|item| item.id == c.id).unwrap();
        assert_eq!(stored_c.updated_at, c.updated_at);
    }

    #[test]
    fn sample_style_inserts_line_plans_up_in_the_order_given() {
        let db = Database::open_in_memory().unwrap();
        let mut items = vec![
            Item::new(MediaKind::Game, "Tunic"),
            Item::new(MediaKind::Game, "Disco Elysium"),
            Item::new(MediaKind::Book, "Piranesi"),
        ];
        db.insert_all(&mut items).unwrap();
        let ranks: Vec<_> = items.iter().map(|item| item.backlog_rank).collect();
        assert_eq!(ranks, [Some(1), Some(2), Some(1)]);
    }

    #[test]
    fn upgrading_from_version_2_ranks_existing_plans_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE items (
                 id INTEGER PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL,
                 creator TEXT NOT NULL DEFAULT '', year INTEGER, status TEXT NOT NULL,
                 rating INTEGER, progress INTEGER, progress_total INTEGER,
                 platform TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '',
                 started_on TEXT, finished_on TEXT, notes TEXT NOT NULL DEFAULT '',
                 created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                 cover_file TEXT, cover_source TEXT, cover_url TEXT,
                 cover_locked INTEGER NOT NULL DEFAULT 0, cover_checked_at TEXT);
             INSERT INTO items (kind, title, status, created_at, updated_at) VALUES
                 ('book', 'Newer plan', 'planned', '2026-03-01T00:00:00Z', '2026-03-01T00:00:00Z'),
                 ('book', 'Older plan', 'planned', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                 ('book', 'Reading', 'in_progress', '2025-01-01T00:00:00Z', '2025-01-01T00:00:00Z'),
                 ('game', 'Only game', 'planned', '2026-06-01T00:00:00Z', '2026-06-01T00:00:00Z');
             PRAGMA user_version = 2;",
        )
        .unwrap();
        drop(old);

        let db = Database::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let ranks: Vec<(String, Option<i64>)> = db
            .items()
            .unwrap()
            .into_iter()
            .map(|item| (item.title, item.backlog_rank))
            .collect();
        assert_eq!(
            ranks,
            [
                ("Newer plan".to_owned(), Some(2)),
                ("Older plan".to_owned(), Some(1)),
                ("Reading".to_owned(), None),
                ("Only game".to_owned(), Some(1)),
            ]
        );
    }

    #[test]
    fn covers_are_stored_separately_from_edits() {
        let db = Database::open_in_memory().unwrap();
        let mut item = sample();
        db.save(&mut item).unwrap();
        let id = item.id.unwrap();
        let updated_before = db.items().unwrap()[0].updated_at;

        let cover = Cover {
            file: "1-0a1b2c3d.jpg".into(),
            source: "Open Library".into(),
            url: Some("https://covers.openlibrary.org/b/id/1-L.jpg".into()),
        };
        let checked = Timestamp::now();
        db.set_cover(id, Some(&cover), false, Some(checked))
            .unwrap();
        let loaded = &db.items().unwrap()[0];
        assert_eq!(loaded.cover.as_ref(), Some(&cover));
        assert_eq!(loaded.cover_checked_at, Some(checked));
        assert_eq!(loaded.updated_at, updated_before, "a cover isn't an edit");

        // Saving an edit made from a copy without the cover keeps the cover.
        item.notes = "Edited".into();
        db.save(&mut item).unwrap();
        assert_eq!(db.items().unwrap()[0].cover.as_ref(), Some(&cover));

        db.set_cover(id, None, true, None).unwrap();
        let loaded = &db.items().unwrap()[0];
        assert_eq!(loaded.cover, None);
        assert!(loaded.cover_locked);
    }

    #[test]
    fn ignores_cover_file_names_it_did_not_make() {
        let db = Database::open_in_memory().unwrap();
        let mut item = sample();
        db.save(&mut item).unwrap();
        let sneaky = Cover {
            file: "../../evil.dll".into(),
            source: "x".into(),
            url: None,
        };
        db.set_cover(item.id.unwrap(), Some(&sneaky), false, None)
            .unwrap();
        assert_eq!(db.items().unwrap()[0].cover, None);
    }

    #[test]
    fn database_rejects_out_of_range_ratings() {
        let db = Database::open_in_memory().unwrap();
        let mut item = sample();
        item.rating = Some(11);
        assert!(db.save(&mut item).is_err());
    }

    fn goodreads_plan(db: &Database) -> Plan {
        let batch = crate::import::goodreads::read(
            crate::import::goodreads::tests::EXPORT.as_bytes(),
            "goodreads.csv",
        )
        .unwrap();
        crate::import::merge::plan(&batch, &db.items().unwrap(), &db.links().unwrap(), |_| true)
    }

    #[test]
    fn imports_are_saved_with_their_links_and_backlog_order() {
        let db = Database::open_in_memory().unwrap();
        let existing = plan(&db, MediaKind::Book, "Already planned");
        let (saved, _) = db
            .apply_plan(Source::Goodreads, &goodreads_plan(&db))
            .unwrap();
        assert_eq!(saved.len(), 5);
        let items = db.items().unwrap();
        let rank = |title: &str| {
            items
                .iter()
                .find(|item| item.title == title)
                .unwrap()
                .backlog_rank
        };
        assert_eq!(rank("Already planned"), Some(1));
        assert_eq!((rank("Piranesi"), rank("Snow Crash")), (Some(2), Some(3)));
        assert_eq!(rank("Dune"), None);

        let links = db.links().unwrap();
        assert_eq!(links.len(), 5);
        let dune = links.iter().find(|link| link.ext_id == "44767458").unwrap();
        assert_eq!(dune.snapshot.title, "Dune");
        assert_eq!(dune.hint.as_deref(), Some("9780441013593"));
        assert_eq!(
            dune.page().as_deref(),
            Some("https://www.goodreads.com/book/show/44767458")
        );
        assert!(existing.id.is_some());

        // Importing the same file again changes nothing.
        let again = goodreads_plan(&db);
        assert_eq!((again.added(), again.updated(), again.same()), (0, 0, 5));
        assert!(
            db.apply_plan(Source::Goodreads, &again)
                .unwrap()
                .0
                .is_empty()
        );
        assert_eq!(db.items().unwrap().len(), 6);
    }

    #[test]
    fn deleting_an_imported_item_keeps_it_out_of_later_imports() {
        let db = Database::open_in_memory().unwrap();
        db.apply_plan(Source::Goodreads, &goodreads_plan(&db))
            .unwrap();
        let dune = db
            .items()
            .unwrap()
            .into_iter()
            .find(|item| item.title == "Dune")
            .unwrap();
        db.delete(dune.id.unwrap()).unwrap();
        let link = db
            .links()
            .unwrap()
            .into_iter()
            .find(|link| link.ext_id == "44767458")
            .unwrap();
        assert_eq!(link.item_id, None);
        let again = goodreads_plan(&db);
        assert_eq!((again.added(), again.deleted()), (0, 1));
    }

    #[test]
    fn upgrading_from_version_3_adds_links_and_keeps_items() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let db = Database::open(&path).unwrap();
            plan(&db, MediaKind::Film, "Arrival");
            db.conn
                .execute_batch(
                    "DROP TABLE links;
                     ALTER TABLE items DROP COLUMN previous_finishes;
                     PRAGMA user_version = 3;",
                )
                .unwrap();
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(db.items().unwrap().len(), 1);
        assert!(db.links().unwrap().is_empty());
    }

    #[test]
    fn links_from_unknown_sources_are_ignored() {
        let db = Database::open_in_memory().unwrap();
        db.conn
            .execute(
                "INSERT INTO links (source, ext_id, item_id, snapshot, synced_at)
                 VALUES ('trakt', '1', NULL, 'not json', '2026-12-25T00:00:00Z'),
                        ('steam', '753640', NULL, 'not json', '2026-12-25T00:00:00Z')",
                [],
            )
            .unwrap();
        let links = db.links().unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].source, Source::Steam);
        assert_eq!(
            links[0].snapshot,
            Fields::default(),
            "unreadable snapshots start over"
        );
    }

    #[test]
    fn earlier_finishes_are_kept_and_upgraded_libraries_start_without_any() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let db = Database::open(&path).unwrap();
            plan(&db, MediaKind::Film, "Arrival");
            db.conn
                .execute_batch(
                    "ALTER TABLE items DROP COLUMN previous_finishes; PRAGMA user_version = 4;",
                )
                .unwrap();
        }
        let db = Database::open(&path).unwrap();
        let mut arrival = db.items().unwrap().remove(0);
        assert!(arrival.previous_finishes.is_empty());
        arrival.finished_on = Some(jiff::civil::date(2026, 12, 25));
        arrival.previous_finishes =
            vec![jiff::civil::date(2017, 1, 2), jiff::civil::date(2023, 5, 2)];
        db.save(&mut arrival).unwrap();
        let again = db.items().unwrap().remove(0);
        assert_eq!(again.previous_finishes, arrival.previous_finishes);
    }

    #[test]
    fn ids_of_deleted_items_are_not_handed_out_again() {
        let db = Database::open_in_memory().unwrap();
        let mut first = plan(&db, MediaKind::Book, "First");
        let mut newest = plan(&db, MediaKind::Book, "Newest");
        db.save(&mut first).unwrap();
        db.save(&mut newest).unwrap();
        let gone = newest.id.unwrap();
        db.delete(gone).unwrap();
        let mut next = plan(&db, MediaKind::Film, "Next");
        db.save(&mut next).unwrap();
        assert!(next.id.unwrap() > gone);
        assert_eq!(db.items().unwrap().len(), 2);

        // The same after undoing an import, which deletes the newest items.
        let (saved, undo) = db
            .apply_plan(Source::Goodreads, &goodreads_plan(&db))
            .unwrap();
        let highest = saved.iter().filter_map(|item| item.id).max().unwrap();
        db.undo_import(&undo).unwrap();
        let mut after = plan(&db, MediaKind::Game, "After");
        db.save(&mut after).unwrap();
        assert!(after.id.unwrap() > highest);
    }

    #[test]
    fn an_import_can_be_undone() {
        let db = Database::open_in_memory().unwrap();
        let mut mine = plan(&db, MediaKind::Book, "Dune");
        mine.notes = "Mine".into();
        db.save(&mut mine).unwrap();
        let before_items = db.items().unwrap();

        let (_, undo) = db
            .apply_plan(Source::Goodreads, &goodreads_plan(&db))
            .unwrap();
        assert_eq!(undo.added().len(), 4);
        assert!(undo.changes_anything());
        assert_eq!(db.links().unwrap().len(), 5);
        db.undo_import(&undo).unwrap();
        assert_eq!(
            db.items().unwrap(),
            before_items,
            "Dune is as it was, the rest gone"
        );
        assert!(db.links().unwrap().is_empty());

        // Undoing a second import leaves the first one's links as they were.
        db.apply_plan(Source::Goodreads, &goodreads_plan(&db))
            .unwrap();
        let links = db.links().unwrap();
        let (_, again) = db
            .apply_plan(Source::Goodreads, &goodreads_plan(&db))
            .unwrap();
        assert!(!again.changes_anything());
        db.undo_import(&again).unwrap();
        assert_eq!(db.links().unwrap(), links);
    }

    #[test]
    fn backups_are_complete_copies() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("library.db")).unwrap();
        plan(&db, MediaKind::Film, "Arrival");
        let copy = dir.path().join("copy.db");
        db.back_up_to(&copy).unwrap();
        assert_eq!(Database::open(&copy).unwrap().items().unwrap().len(), 1);
        assert!(db.back_up_to(&copy).is_err(), "never over an existing file");
    }

    /// A library file on disk, and somewhere to keep it.
    fn library_file() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        (dir, path)
    }

    #[test]
    fn a_library_cannot_run_code_of_its_own() {
        let (_dir, path) = library_file();
        plan(&Database::open(&path).unwrap(), MediaKind::Book, "Keep me");
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER wipe AFTER INSERT ON items BEGIN DELETE FROM items; END;
                 CREATE VIEW peek AS SELECT notes FROM items;",
            )
            .unwrap();
        let db = Database::open(&path).unwrap();
        plan(&db, MediaKind::Book, "New");
        assert_eq!(db.items().unwrap().len(), 2, "the planted trigger ran");
        assert!(db.conn.execute_batch("SELECT * FROM peek").is_err());
    }

    #[test]
    fn a_damaged_library_is_noticed_and_left_alone() {
        let (_dir, path) = library_file();
        {
            let db = Database::open(&path).unwrap();
            let mut items: Vec<Item> = (0..400)
                .map(|n| {
                    let mut item = Item::new(MediaKind::Book, format!("Book {n}"));
                    item.notes = "n".repeat(300);
                    item
                })
                .collect();
            db.insert_all(&mut items).unwrap();
        }
        let mut bytes = std::fs::read(&path).unwrap();
        let middle = bytes.len() / 4096 / 2 * 4096;
        bytes[middle..middle + 200].fill(0xA5);
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(Database::open(&path), Err(DbError::Damaged(_))));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);

        let page = b"<html>Not a library at all</html>".repeat(40);
        std::fs::write(&path, &page).unwrap();
        assert!(matches!(Database::open(&path), Err(DbError::Damaged(_))));
        assert_eq!(std::fs::read(&path).unwrap(), page);
    }

    #[test]
    fn deleted_notes_leave_the_file() {
        const SECRET: &str = "SECRET-NOTE-73518";
        let holds_it = |path: &Path| {
            let bytes = std::fs::read(path).unwrap();
            bytes
                .windows(SECRET.len())
                .any(|part| part == SECRET.as_bytes())
        };
        let (_dir, path) = library_file();
        let mut item = Item::new(MediaKind::Book, "Diary");
        item.notes = SECRET.into();
        {
            let db = Database::open(&path).unwrap();
            db.save(&mut item).unwrap();
            assert!(holds_it(&path));
            db.delete(item.id.unwrap()).unwrap();
            assert!(!holds_it(&path));
        }

        // Text deleted by a version that only marked it as deleted goes too,
        // once this one has opened the library.
        Connection::open(&path)
            .unwrap()
            .execute_batch(&format!(
                "PRAGMA secure_delete = OFF;
                 CREATE TABLE old (notes TEXT);
                 INSERT INTO old VALUES ('{SECRET}');
                 DROP TABLE old;
                 PRAGMA user_version = 5;"
            ))
            .unwrap();
        assert!(holds_it(&path));
        let db = Database::open(&path).unwrap();
        assert!(!holds_it(&path));
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn ratings_from_an_altered_library_stay_in_range() {
        let db = Database::open_in_memory().unwrap();
        let id = plan(&db, MediaKind::Film, "Arrival").id;
        db.conn
            .execute_batch("PRAGMA ignore_check_constraints = ON; UPDATE items SET rating = 0;")
            .unwrap();
        let items = db.items().unwrap();
        assert_eq!((items[0].id, items[0].rating), (id, None));
    }
}
