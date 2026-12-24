use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use crate::cli::{StatsArgs, StatsFormat};
use crate::html::percentage;
use crate::keymap::chord_label;
use crate::output::write_text;
use crate::store::{ChordCount, Scope, Store, Totals};
use crate::table::new_table;

const DEFAULT_TABLE_ROWS: u32 = 20;

/// Prints the most used shortcuts or keys.
///
/// # Arguments
/// * `database` - Location of the database, which may not exist yet.
/// * `arguments` - What to count and how to print it.
///
/// # Returns
/// An error when the database cannot be read or printing fails.
pub fn run(database: &Path, arguments: &StatsArgs) -> Result<()> {
    let scope = Scope {
        start_seconds: arguments.since.start_seconds,
        shortcuts_only: !arguments.keys,
    };
    let limit = match arguments.format {
        StatsFormat::Table => arguments.limit.or(Some(DEFAULT_TABLE_ROWS)),
        StatsFormat::Json | StatsFormat::Csv => arguments.limit,
    };
    let (rows, totals) = match Store::open_readonly(database)? {
        Some(store) => (store.most_used(scope, limit)?, store.totals(scope)?),
        None => (Vec::new(), Totals::default()),
    };

    let noun = if arguments.keys { "key" } else { "shortcut" };
    let period = &arguments.since.label;
    let text = match arguments.format {
        StatsFormat::Table if rows.is_empty() => format!("No {noun}s recorded ({period}).\n"),
        StatsFormat::Table => to_table(&rows, totals, noun, period),
        StatsFormat::Json => to_json(&rows, noun)?,
        StatsFormat::Csv => to_csv(&rows, noun),
    };
    if arguments.format != StatsFormat::Table {
        eprintln!("{} {noun}s ({period})", rows.len());
    }
    write_text(&text, None)
}

fn to_table(rows: &[ChordCount], totals: Totals, noun: &str, period: &str) -> String {
    let mut table = new_table(&["#", noun, "count", "share"]);
    for (index, row) in rows.iter().enumerate() {
        table.add_row([
            (index + 1).to_string(),
            chord_label(&row.chord),
            row.count.to_string(),
            format!("{:.1}%", percentage(row.count, totals.presses)),
        ]);
    }
    format!(
        "{table}\n{} presses, {} different {noun}s ({period})\n",
        totals.presses, totals.distinct
    )
}

fn to_json(rows: &[ChordCount], noun: &str) -> Result<String> {
    let records: Vec<_> = rows
        .iter()
        .map(|row| serde_json::json!({ noun: row.chord.canonical_name(), "count": row.count }))
        .collect();
    Ok(serde_json::to_string_pretty(&records)? + "\n")
}

fn to_csv(rows: &[ChordCount], noun: &str) -> String {
    let mut text = format!("{noun},count\n");
    for row in rows {
        let _ = writeln!(text, "{},{}", row.chord.canonical_name(), row.count);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Chord, Modifiers};

    fn rows() -> Vec<ChordCount> {
        vec![ChordCount {
            chord: Chord::new(Modifiers::CTRL, 51, "comma"),
            count: 4,
        }]
    }

    #[test]
    fn csv_uses_keysym_names_so_fields_need_no_quoting() {
        assert_eq!(
            to_csv(&rows(), "shortcut"),
            "shortcut,count\nCtrl+comma,4\n"
        );
    }

    #[test]
    fn json_is_an_array_of_objects() {
        let text = to_json(&rows(), "shortcut").unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value[0]["shortcut"], "Ctrl+comma");
        assert_eq!(value[0]["count"], 4);
    }
}
