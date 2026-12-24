use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, named_params};

use crate::aggregate::RollupRow;
use crate::model::{Chord, Modifiers};

const SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = "
    BEGIN;
    CREATE TABLE chords (
        id       INTEGER PRIMARY KEY,
        mods     INTEGER NOT NULL,
        key_code INTEGER NOT NULL,
        symbol   TEXT    NOT NULL,
        UNIQUE (mods, key_code)
    );
    CREATE TABLE apps (
        id   INTEGER PRIMARY KEY,
        name TEXT    NOT NULL UNIQUE
    );
    CREATE TABLE rollup (
        bucket   INTEGER NOT NULL,
        chord_id INTEGER NOT NULL REFERENCES chords(id),
        app_id   INTEGER NOT NULL REFERENCES apps(id),
        count    INTEGER NOT NULL,
        PRIMARY KEY (bucket, chord_id, app_id)
    ) WITHOUT ROWID;
    CREATE INDEX rollup_by_chord ON rollup(chord_id);
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    INSERT INTO apps (id, name) VALUES (0, 'unknown');
    PRAGMA user_version = 2;
    COMMIT;
";

const UNKNOWN_APP_ID: i64 = 0;

const FROM: &str = "FROM rollup r JOIN chords c ON c.id = r.chord_id";

const WHERE: &str =
    "WHERE r.bucket >= :start AND (NOT :shortcuts_only OR c.mods & :shortcut_modifiers)";

#[derive(Debug, Clone, Copy)]
pub struct Scope {
    pub start_seconds: i64,
    pub shortcuts_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChordCount {
    pub chord: Chord,
    pub count: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub presses: i64,
    pub distinct: i64,
}

pub struct Store {
    connection: Connection,
}

impl Store {
    /// Opens the database for writing, creating it when it does not exist.
    ///
    /// # Arguments
    /// * `path` - Location of the database file; its directory must exist.
    ///
    /// # Returns
    /// The opened store, or an error when the file cannot be opened or was
    /// written with a different schema version.
    pub fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)
            .with_context(|| format!("opening database {}", path.display()))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        create_schema(&connection)
            .with_context(|| format!("preparing database {}", path.display()))?;
        Ok(Self { connection })
    }

    /// Opens the database for reading.
    ///
    /// # Arguments
    /// * `path` - Location of the database file.
    ///
    /// # Returns
    /// The opened store, or `None` when nothing has been recorded yet.
    pub fn open_readonly(path: &Path) -> Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("opening database {}", path.display()))?;
        Ok(Some(Self { connection }))
    }

    /// Adds counts to the database in a single transaction.
    ///
    /// # Arguments
    /// * `rows` - Counts to add to whatever their buckets already hold.
    /// * `layout_name` - Keyboard layout the rows were recorded with.
    /// * `recorded_at` - Time of the write, in seconds since the Unix epoch.
    pub fn write_rollup(
        &mut self,
        rows: &[RollupRow],
        layout_name: &str,
        recorded_at: i64,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        {
            let mut upsert_chord = transaction.prepare(
                "INSERT INTO chords (mods, key_code, symbol) VALUES (?1, ?2, ?3)
                 ON CONFLICT(mods, key_code) DO UPDATE SET symbol = excluded.symbol
                 RETURNING id",
            )?;
            let mut upsert_count = transaction.prepare(
                "INSERT INTO rollup (bucket, chord_id, app_id, count)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(bucket, chord_id, app_id)
                 DO UPDATE SET count = count + excluded.count",
            )?;
            let mut upsert_meta = transaction.prepare(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?;

            for row in rows {
                let chord = &row.chord;
                let chord_id: i64 = upsert_chord.query_row(
                    (chord.modifiers.bits(), chord.key_code, &chord.keysym_name),
                    |record| record.get(0),
                )?;
                upsert_count.execute((row.bucket_start, chord_id, UNKNOWN_APP_ID, row.count))?;
            }
            upsert_meta.execute(("layout", layout_name))?;
            upsert_meta.execute(("last_activity", recorded_at.to_string()))?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn last_activity(&self) -> Result<Option<i64>> {
        Ok(self
            .meta("last_activity")?
            .and_then(|value| value.parse().ok()))
    }

    pub fn layout_name(&self) -> Result<Option<String>> {
        self.meta("layout")
    }

    fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row("SELECT value FROM meta WHERE key = ?1", (key,), |record| {
                record.get(0)
            })
            .optional()?)
    }

    /// Ranks what was pressed, busiest first.
    ///
    /// # Arguments
    /// * `scope` - Which presses to count. Without `shortcuts_only`, a key is
    ///   counted once per press whatever modifiers were held.
    /// * `limit` - Maximum number of rows, or `None` for all of them.
    ///
    /// # Returns
    /// The chords with their press counts. Without `shortcuts_only` they carry no
    /// modifiers.
    pub fn most_used(&self, scope: Scope, limit: Option<u32>) -> Result<Vec<ChordCount>> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT CASE WHEN :shortcuts_only THEN c.mods ELSE 0 END AS shown_mods,
                    c.key_code, MAX(c.symbol), SUM(r.count) AS total
             {FROM} {WHERE}
             GROUP BY shown_mods, c.key_code
             ORDER BY total DESC, MAX(c.symbol), shown_mods
             LIMIT :limit"
        ))?;
        let rows = statement.query_map(
            named_params! {
                ":start": scope.start_seconds,
                ":shortcuts_only": scope.shortcuts_only,
                ":shortcut_modifiers": Modifiers::SHORTCUT.bits(),
                ":limit": limit.map_or(-1, i64::from),
            },
            |record| {
                let modifiers = Modifiers::from_bits_truncate(record.get(0)?);
                Ok(ChordCount {
                    chord: Chord::new(modifiers, record.get(1)?, record.get::<_, String>(2)?),
                    count: record.get(3)?,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn totals(&self, scope: Scope) -> Result<Totals> {
        Ok(self.connection.query_row(
            &format!(
                "SELECT COALESCE(SUM(r.count), 0),
                        COUNT(DISTINCT CASE WHEN :shortcuts_only THEN c.id ELSE c.key_code END)
                 {FROM} {WHERE}"
            ),
            named_params! {
                ":start": scope.start_seconds,
                ":shortcuts_only": scope.shortcuts_only,
                ":shortcut_modifiers": Modifiers::SHORTCUT.bits(),
            },
            |record| {
                Ok(Totals {
                    presses: record.get(0)?,
                    distinct: record.get(1)?,
                })
            },
        )?)
    }

    /// Sums every key press per hourly bucket.
    ///
    /// # Arguments
    /// * `start_seconds` - Earliest bucket, in seconds since the Unix epoch.
    ///
    /// # Returns
    /// Pairs of bucket start and press count, oldest first.
    pub fn hourly_totals(&self, start_seconds: i64) -> Result<Vec<(i64, i64)>> {
        let mut statement = self.connection.prepare(
            "SELECT bucket, SUM(count) FROM rollup WHERE bucket >= ?1
             GROUP BY bucket ORDER BY bucket",
        )?;
        let rows = statement.query_map((start_seconds,), |record| {
            Ok((record.get(0)?, record.get(1)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

fn create_schema(connection: &Connection) -> Result<()> {
    let version: i64 =
        connection.pragma_query_value(None, "user_version", |record| record.get(0))?;
    match version {
        SCHEMA_VERSION => Ok(()),
        0 => Ok(connection.execute_batch(SCHEMA)?),
        other => bail!("schema version {other} is not supported, expected {SCHEMA_VERSION}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYS: Scope = Scope {
        start_seconds: 0,
        shortcuts_only: false,
    };
    const SHORTCUTS: Scope = Scope {
        start_seconds: 0,
        shortcuts_only: true,
    };

    fn row(bucket_start: i64, modifiers: Modifiers, key: char, count: u32) -> RollupRow {
        RollupRow {
            bucket_start,
            chord: Chord::new(modifiers, key as u16, key),
            count,
        }
    }

    fn control(key: char, count: u32) -> RollupRow {
        row(0, Modifiers::CTRL, key, count)
    }

    fn store_with(rows: &[RollupRow]) -> Store {
        let connection = Connection::open_in_memory().unwrap();
        create_schema(&connection).unwrap();
        let mut store = Store { connection };
        store.write_rollup(rows, "us", 1234).unwrap();
        store
    }

    fn names(rows: &[ChordCount]) -> Vec<String> {
        rows.iter().map(|row| row.chord.canonical_name()).collect()
    }

    #[test]
    fn a_database_can_be_reopened_and_read() {
        let directory =
            std::env::temp_dir().join(format!("typetrace-store-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("typetrace.db");
        assert!(Store::open_readonly(&path).unwrap().is_none());

        for _ in 0..2 {
            let mut store = Store::open(&path).unwrap();
            store.write_rollup(&[control('c', 2)], "us", 0).unwrap();
        }
        let store = Store::open_readonly(&path).unwrap().unwrap();
        assert_eq!(store.totals(KEYS).unwrap().presses, 4);

        drop(store);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn an_unknown_schema_version_is_refused() {
        let connection = Connection::open_in_memory().unwrap();
        connection.pragma_update(None, "user_version", 1).unwrap();
        assert!(create_schema(&connection).is_err());
    }

    #[test]
    fn a_key_keeps_its_counts_when_the_layout_renames_it() {
        let pressed = |keysym_name: &str, count| RollupRow {
            bucket_start: 0,
            chord: Chord::new(Modifiers::CTRL, 21, keysym_name),
            count,
        };
        let mut store = store_with(&[pressed("z", 4)]);
        store.write_rollup(&[pressed("y", 3)], "ch", 0).unwrap();

        let rows = store.most_used(SHORTCUTS, None).unwrap();
        assert_eq!(names(&rows), ["Ctrl+y"]);
        assert_eq!(rows[0].count, 7);
        assert_eq!(store.layout_name().unwrap().as_deref(), Some("ch"));
    }

    #[test]
    fn shortcuts_exclude_typing() {
        let store = store_with(&[
            row(0, Modifiers::empty(), 'j', 30),
            row(0, Modifiers::SHIFT, 'j', 10),
            control('c', 5),
        ]);
        assert_eq!(
            names(&store.most_used(SHORTCUTS, None).unwrap()),
            ["Ctrl+c"]
        );
        assert_eq!(store.totals(SHORTCUTS).unwrap().presses, 5);
        assert_eq!(store.totals(KEYS).unwrap().presses, 45);
    }

    #[test]
    fn the_key_view_merges_a_key_across_modifiers() {
        let store = store_with(&[row(0, Modifiers::empty(), 'c', 2), control('c', 5)]);
        let rows = store.most_used(KEYS, None).unwrap();
        assert_eq!(names(&rows), ["c"]);
        assert_eq!(rows[0].count, 7);
        assert_eq!(store.totals(KEYS).unwrap().distinct, 1);
    }

    #[test]
    fn rows_are_ordered_by_count_and_limited() {
        let store = store_with(&[control('c', 2), control('v', 9), control('x', 1)]);
        let rows = store.most_used(SHORTCUTS, Some(2)).unwrap();
        assert_eq!(names(&rows), ["Ctrl+v", "Ctrl+c"]);
    }

    #[test]
    fn older_buckets_are_excluded() {
        let store = store_with(&[control('c', 4), row(7200, Modifiers::CTRL, 'v', 1)]);
        let recent = Scope {
            start_seconds: 3600,
            ..KEYS
        };
        assert_eq!(names(&store.most_used(recent, None).unwrap()), ["v"]);
        assert_eq!(store.hourly_totals(3600).unwrap(), [(7200, 1)]);
    }

    #[test]
    fn writing_rows_records_the_activity_time() {
        let store = store_with(&[control('c', 1)]);
        assert_eq!(store.last_activity().unwrap(), Some(1234));
    }
}
