//! Database schema and migrations.

use rusqlite_migration::{M, Migrations};

/// Returns the ordered migration set defining the current schema.
pub fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(
            r"
            CREATE TABLE chords (
                id        INTEGER PRIMARY KEY,
                canonical TEXT    NOT NULL UNIQUE,
                mods      INTEGER NOT NULL,
                key_code  INTEGER NOT NULL,
                symbol    TEXT    NOT NULL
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
            ",
        ),
        // Identify a chord by its physical key and modifiers rather than by its
        // layout-dependent name, merging rows that named the same key twice.
        M::up(
            r"
            CREATE TABLE keyed (
                id       INTEGER PRIMARY KEY,
                mods     INTEGER NOT NULL,
                key_code INTEGER NOT NULL,
                symbol   TEXT    NOT NULL,
                UNIQUE (mods, key_code)
            );
            INSERT INTO keyed (mods, key_code, symbol)
                SELECT mods, key_code, MAX(symbol) FROM chords GROUP BY mods, key_code;

            CREATE TABLE rollup_keyed (
                bucket   INTEGER NOT NULL,
                chord_id INTEGER NOT NULL REFERENCES keyed(id),
                app_id   INTEGER NOT NULL REFERENCES apps(id),
                count    INTEGER NOT NULL,
                PRIMARY KEY (bucket, chord_id, app_id)
            ) WITHOUT ROWID;
            INSERT INTO rollup_keyed (bucket, chord_id, app_id, count)
                SELECT r.bucket, k.id, r.app_id, SUM(r.count)
                FROM rollup r
                JOIN chords c ON c.id = r.chord_id
                JOIN keyed k ON k.mods = c.mods AND k.key_code = c.key_code
                GROUP BY r.bucket, k.id, r.app_id;

            DROP TABLE rollup;
            DROP TABLE chords;
            ALTER TABLE keyed RENAME TO chords;
            ALTER TABLE rollup_keyed RENAME TO rollup;
            CREATE INDEX rollup_by_chord ON rollup(chord_id);
            ",
        ),
    ])
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;

    #[test]
    fn migrations_are_valid() {
        assert!(migrations().validate().is_ok());
    }

    #[test]
    fn rows_naming_one_key_twice_are_merged() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        migrations().to_version(&mut conn, 1).unwrap();
        // The same key recorded under two layouts, plus an unrelated key.
        conn.execute_batch(
            "INSERT INTO chords VALUES (1, 'Ctrl+z', 1, 21, 'z'), (2, 'Ctrl+y', 1, 21, 'y'),
                                       (3, 'Ctrl+c', 1, 46, 'c');
             INSERT INTO rollup VALUES (0, 1, 0, 4), (0, 2, 0, 3), (0, 3, 0, 5);",
        )
        .unwrap();

        migrations().to_latest(&mut conn).unwrap();

        let rows: Vec<(i64, i64)> = conn
            .prepare(
                "SELECT c.key_code, r.count FROM rollup r JOIN chords c ON c.id = r.chord_id
                 ORDER BY c.key_code",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows, [(21, 7), (46, 5)]);
    }
}
