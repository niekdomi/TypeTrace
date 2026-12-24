//! SQLite-backed storage for aggregated key counts.

mod schema;

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, ToSql};

use crate::aggregate::RollupRow;
use crate::model::{Chord, KeyId, Modifiers};

/// Identifier used for rows whose focused application is unknown.
const UNKNOWN_APP_ID: i64 = 0;

/// Tables every reporting query reads from.
const FROM: &str = "FROM rollup r
                    JOIN chords c ON c.id = r.chord_id
                    JOIN apps a ON a.id = r.app_id";

/// The [`Scope`] restriction every reporting query applies.
const WHERE: &str = "WHERE r.bucket >= :since
                       AND (:app IS NULL OR a.name LIKE '%' || :app || '%')
                       AND (:chords = 0 OR c.mods != 0)";

/// Which recorded rows a report covers.
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a> {
    /// Earliest bucket, in epoch seconds.
    pub since: i64,
    /// Only applications whose name contains this substring.
    pub app: Option<&'a str>,
    /// Only presses made with a modifier held, named as combinations.
    pub chords: bool,
}

impl Scope<'_> {
    /// The same window, counting every key press.
    const fn all_keys(self) -> Self {
        Self {
            chords: false,
            ..self
        }
    }

    fn params(&self) -> [(&str, &dyn ToSql); 3] {
        [
            (":since", &self.since),
            (":app", &self.app),
            (":chords", &self.chords),
        ]
    }
}

/// One row of the "most used" report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopRow {
    /// A combination such as `Ctrl+c` with [`Scope::chords`], else a keysym name.
    pub label: String,
    /// The application, or empty when the scope does not filter by one.
    pub app: String,
    pub count: i64,
}

/// One physical key and how often it was pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRow {
    pub key_code: u16,
    pub symbol: String,
    pub count: i64,
}

/// Aggregate totals over a reporting window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub total: i64,
    /// Distinct combinations with [`Scope::chords`], else distinct keys.
    pub distinct: i64,
}

/// Identifies the file a connection is bound to, so replacement is detectable.
type FileIdentity = (u64, u64);

/// Returns the device and inode of `path`, or `None` when it does not exist.
fn file_identity(path: &Path) -> Option<FileIdentity> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

/// Handle to the typetrace database.
pub struct Store {
    conn: Connection,
    path: PathBuf,
    identity: Option<FileIdentity>,
}

impl Store {
    /// Opens the database for reading and writing, applying migrations.
    pub fn open(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)
            .with_context(|| format!("opening database {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        schema::migrations()
            .to_latest(&mut conn)
            .context("applying database migrations")?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
            identity: file_identity(path),
        })
    }

    /// Opens the database read-only, failing when it does not exist yet.
    pub fn open_readonly(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("opening database {}", path.display()))?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
            identity: file_identity(path),
        })
    }

    /// Opens the database read-only, or `None` when it does not exist yet.
    pub fn open_readonly_if_exists(path: &Path) -> Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        Self::open_readonly(path).map(Some)
    }

    /// Reopens the database when its file was deleted or replaced underneath us.
    ///
    /// `SQLite` happily keeps writing to an unlinked file, so without this check
    /// a deleted database would swallow every later write in silence.
    fn ensure_live(&mut self) -> Result<()> {
        if self.identity.is_none() || file_identity(&self.path) == self.identity {
            return Ok(());
        }
        tracing::warn!(
            path = %self.path.display(),
            "database file was deleted or replaced; reopening (anything written since is lost)"
        );
        *self = Self::open(&self.path)?;
        Ok(())
    }

    /// Writes aggregated rows, merging counts into existing buckets.
    ///
    /// Recording the activity timestamp is part of the same transaction, so an
    /// idle daemon performs no writes at all.
    pub fn write_rollup(&mut self, rows: &[RollupRow], at: i64) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        self.ensure_live()?;
        let tx = self.conn.transaction()?;
        {
            // The symbol is a label: it follows whatever layout is current.
            let mut upsert_chord = tx.prepare(
                "INSERT INTO chords (mods, key_code, symbol) VALUES (?1, ?2, ?3)
                 ON CONFLICT(mods, key_code) DO UPDATE SET symbol = excluded.symbol
                 RETURNING id",
            )?;
            let mut upsert_app = tx.prepare(
                "INSERT INTO apps (name) VALUES (?1)
                 ON CONFLICT(name) DO UPDATE SET name = excluded.name
                 RETURNING id",
            )?;
            let mut upsert_count = tx.prepare(
                "INSERT INTO rollup (bucket, chord_id, app_id, count)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(bucket, chord_id, app_id)
                 DO UPDATE SET count = count + excluded.count",
            )?;

            for row in rows {
                let chord = &row.chord;
                let chord_id: i64 = upsert_chord
                    .query_row((chord.mods.bits(), chord.key.0, &chord.symbol), |r| {
                        r.get(0)
                    })?;
                let app_id = match &row.app {
                    None => UNKNOWN_APP_ID,
                    Some(name) => upsert_app.query_row((name,), |r| r.get(0))?,
                };
                upsert_count.execute((row.bucket, chord_id, app_id, row.count))?;
            }

            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('last_activity', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                (at.to_string(),),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Reads the time the daemon last recorded a key press.
    pub fn last_activity(&self) -> Result<Option<i64>> {
        Ok(self.get_meta("last_activity")?.and_then(|v| v.parse().ok()))
    }

    /// Stores a metadata value.
    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            (key, value),
        )?;
        Ok(())
    }

    /// Reads a metadata value.
    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", (key,), |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Most-pressed keys, or combinations with [`Scope::chords`], busiest first.
    pub fn top(&self, scope: &Scope, limit: u32) -> Result<Vec<TopRow>> {
        let sql = format!(
            "SELECT CASE WHEN :chords THEN c.mods ELSE 0 END AS m, c.key_code, MAX(c.symbol),
                    CASE WHEN :app IS NULL THEN '' ELSE a.name END AS app_name,
                    SUM(r.count) AS total
             {FROM} {WHERE}
             GROUP BY m, c.key_code, app_name
             ORDER BY total DESC, MAX(c.symbol), m
             LIMIT :limit"
        );
        let mut params = scope.params().to_vec();
        params.push((":limit", &limit));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params.as_slice(), |row| {
            let symbol: String = row.get(2)?;
            let label = if scope.chords {
                let mods = Modifiers::from_bits_truncate(row.get(0)?);
                Chord::new(mods, KeyId(row.get(1)?), symbol).canonical()
            } else {
                symbol
            };
            Ok(TopRow {
                label,
                app: row.get(3)?,
                count: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Press counts per physical key, for the keyboard heatmap.
    pub fn by_key(&self, scope: &Scope) -> Result<Vec<KeyRow>> {
        let sql = format!(
            "SELECT c.key_code, MAX(c.symbol), SUM(r.count) {FROM} {WHERE}
             GROUP BY c.key_code"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(scope.all_keys().params().as_slice(), |row| {
            Ok(KeyRow {
                key_code: row.get(0)?,
                symbol: row.get(1)?,
                count: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Press totals per time bucket, oldest first.
    pub fn by_bucket(&self, scope: &Scope) -> Result<Vec<(i64, i64)>> {
        let sql = format!(
            "SELECT r.bucket, SUM(r.count) {FROM} {WHERE}
             GROUP BY r.bucket ORDER BY r.bucket"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(scope.all_keys().params().as_slice(), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Totals over the same rows as [`Store::top`].
    pub fn summary(&self, scope: &Scope) -> Result<Summary> {
        let sql = format!(
            "SELECT COALESCE(SUM(r.count), 0),
                    COUNT(DISTINCT CASE WHEN :chords THEN c.id ELSE c.key_code END)
             {FROM} {WHERE}"
        );
        Ok(self
            .conn
            .query_row(&sql, scope.params().as_slice(), |row| {
                Ok(Summary {
                    total: row.get(0)?,
                    distinct: row.get(1)?,
                })
            })?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Scope = Scope {
        since: 0,
        app: None,
        chords: false,
    };
    const CHORDS: Scope = Scope {
        chords: true,
        ..ALL
    };

    /// A Ctrl-modified press, with a distinct scancode per symbol.
    fn row(bucket: i64, symbol: &str, app: Option<&str>, count: u32) -> RollupRow {
        let code = u16::from(symbol.bytes().next().unwrap_or(b'?'));
        RollupRow {
            bucket,
            chord: Chord::new(Modifiers::CTRL, KeyId(code), symbol),
            app: app.map(str::to_string),
            count,
        }
    }

    fn store() -> Store {
        let mut conn = Connection::open_in_memory().unwrap();
        schema::migrations().to_latest(&mut conn).unwrap();
        Store {
            conn,
            path: PathBuf::from(":memory:"),
            identity: None,
        }
    }

    fn labels(rows: &[TopRow]) -> Vec<&str> {
        rows.iter().map(|r| r.label.as_str()).collect()
    }

    /// A unique scratch directory that is removed when the guard drops.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("typetrace-{tag}-{}-{unique}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_deleted_database_is_recreated_on_the_next_write() {
        let dir = TempDir::new("deleted");
        let path = dir.0.join("typetrace.db");

        let mut store = Store::open(&path).unwrap();
        store.write_rollup(&[row(0, "c", None, 1)], 1).unwrap();
        assert!(path.exists());

        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        assert!(!path.exists());

        store.write_rollup(&[row(0, "v", None, 7)], 2).unwrap();
        assert!(
            path.exists(),
            "the write should have recreated the database"
        );

        let fresh = Store::open_readonly(&path).unwrap();
        let top = fresh.top(&ALL, 10).unwrap();
        assert_eq!(labels(&top), ["v"], "only post-recovery rows survive");
        assert_eq!(top[0].count, 7);
    }

    #[test]
    fn a_replaced_database_is_reopened() {
        let dir = TempDir::new("replaced");
        let path = dir.0.join("typetrace.db");

        let mut store = Store::open(&path).unwrap();
        store.write_rollup(&[row(0, "c", None, 1)], 1).unwrap();

        std::fs::remove_file(&path).unwrap();
        Store::open(&path)
            .unwrap()
            .write_rollup(&[row(0, "s", None, 3)], 2)
            .unwrap();

        store.write_rollup(&[row(0, "v", None, 5)], 3).unwrap();

        let fresh = Store::open_readonly(&path).unwrap();
        assert_eq!(
            fresh.summary(&ALL).unwrap().total,
            8,
            "writes should land in the replacement file"
        );
    }

    #[test]
    fn a_key_keeps_its_counts_when_the_layout_renames_it() {
        let mut store = store();
        let pressed = |symbol: &str, count| RollupRow {
            bucket: 0,
            chord: Chord::new(Modifiers::CTRL, KeyId(21), symbol),
            app: None,
            count,
        };
        store.write_rollup(&[pressed("z", 4)], 0).unwrap();
        store.write_rollup(&[pressed("y", 3)], 0).unwrap();

        let top = store.top(&CHORDS, 10).unwrap();
        assert_eq!(
            labels(&top),
            ["Ctrl+y"],
            "the label follows the current layout"
        );
        assert_eq!(top[0].count, 7);
        assert_eq!(store.by_key(&ALL).unwrap()[0].key_code, 21);
    }

    #[test]
    fn chords_only_excludes_unmodified_key_presses() {
        let mut store = store();
        let plain = RollupRow {
            bucket: 0,
            chord: Chord::new(Modifiers::empty(), KeyId(36), "j"),
            app: None,
            count: 40,
        };
        store
            .write_rollup(&[plain, row(0, "c", None, 5)], 0)
            .unwrap();

        assert_eq!(store.top(&ALL, 10).unwrap().len(), 2);
        assert_eq!(labels(&store.top(&CHORDS, 10).unwrap()), ["Ctrl+c"]);
        assert_eq!(store.summary(&CHORDS).unwrap().total, 5);
        assert_eq!(store.summary(&ALL).unwrap().total, 45);
    }

    #[test]
    fn the_key_view_merges_a_key_across_modifiers() {
        let mut store = store();
        let plain = RollupRow {
            chord: Chord::new(Modifiers::empty(), KeyId(u16::from(b'c')), "c"),
            ..row(0, "c", None, 2)
        };
        store
            .write_rollup(&[plain, row(0, "c", None, 5)], 0)
            .unwrap();

        let top = store.top(&ALL, 10).unwrap();
        assert_eq!(labels(&top), ["c"]);
        assert_eq!(top[0].count, 7);
        assert_eq!(store.summary(&ALL).unwrap().distinct, 1);
        assert_eq!(store.summary(&CHORDS).unwrap().distinct, 1);
    }

    #[test]
    fn a_missing_database_reads_as_absent_rather_than_failing() {
        let dir = TempDir::new("missing");
        let path = dir.0.join("nothing.db");
        assert!(Store::open_readonly_if_exists(&path).unwrap().is_none());
    }

    #[test]
    fn counts_merge_into_the_same_bucket() {
        let mut store = store();
        store.write_rollup(&[row(0, "c", None, 2)], 10).unwrap();
        store.write_rollup(&[row(0, "c", None, 3)], 20).unwrap();
        let top = store.top(&ALL, 10).unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].count, 5);
    }

    #[test]
    fn top_is_ordered_by_count() {
        let mut store = store();
        store
            .write_rollup(&[row(0, "c", None, 2), row(0, "v", None, 9)], 0)
            .unwrap();
        assert_eq!(labels(&store.top(&ALL, 10).unwrap()), ["v", "c"]);
        assert_eq!(
            labels(&store.top(&CHORDS, 10).unwrap()),
            ["Ctrl+v", "Ctrl+c"]
        );
    }

    #[test]
    fn top_filters_by_app() {
        let mut store = store();
        store
            .write_rollup(
                &[
                    row(0, "c", Some("firefox"), 4),
                    row(0, "v", Some("kitty"), 7),
                ],
                0,
            )
            .unwrap();
        let firefox = Scope {
            app: Some("firefox"),
            ..ALL
        };
        let top = store.top(&firefox, 10).unwrap();
        assert_eq!(labels(&top), ["c"]);
        assert_eq!(top[0].app, "firefox");

        let summary = store.summary(&firefox).unwrap();
        assert_eq!(summary.total, 4);
        assert_eq!(summary.distinct, 1);
    }

    #[test]
    fn since_excludes_older_buckets() {
        let mut store = store();
        store
            .write_rollup(&[row(0, "c", None, 4), row(10_000, "v", None, 1)], 0)
            .unwrap();
        let recent = Scope {
            since: 5_000,
            ..ALL
        };
        assert_eq!(labels(&store.top(&recent, 10).unwrap()), ["v"]);
        assert_eq!(store.by_bucket(&recent).unwrap(), [(10_000, 1)]);
    }

    #[test]
    fn summary_reports_totals() {
        let mut store = store();
        store
            .write_rollup(&[row(0, "c", None, 4), row(0, "v", None, 1)], 0)
            .unwrap();
        let summary = store.summary(&ALL).unwrap();
        assert_eq!(summary.total, 5);
        assert_eq!(summary.distinct, 2);
    }

    #[test]
    fn writing_rows_records_the_activity_time() {
        let mut store = store();
        store.write_rollup(&[row(0, "c", None, 1)], 1234).unwrap();
        assert_eq!(store.last_activity().unwrap(), Some(1234));
    }

    #[test]
    fn an_empty_batch_writes_nothing() {
        let mut store = store();
        store.write_rollup(&[], 1234).unwrap();
        assert_eq!(store.last_activity().unwrap(), None);
        assert_eq!(store.summary(&ALL).unwrap().total, 0);
    }
}
