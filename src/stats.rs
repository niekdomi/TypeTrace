use std::fmt::Write as _;

use anyhow::Result;

use crate::cli::{ExportArgs, ExportFormat, FilterArgs, StatsArgs};
use crate::config::Config;
use crate::html::percentage;
use crate::keymap::chord_label;
use crate::output::write_text;
use crate::paths::Paths;
use crate::report;
use crate::store::{ChordCount, Scope, Store, Totals};
use crate::table::new_table;

pub fn print_table(paths: &Paths, arguments: &StatsArgs) -> Result<()> {
    let filters = &arguments.filters;
    let scope = scope(filters);
    let (rows, totals) = match Store::open_readonly(&paths.database)? {
        Some(store) => (
            store.most_used(scope, Some(arguments.limit))?,
            store.totals(scope)?,
        ),
        None => (Vec::new(), Totals::default()),
    };
    if rows.is_empty() {
        println!("Nothing recorded, {}.", filters.since.label);
        return Ok(());
    }

    let (heading, plural) = if filters.chords {
        ("Shortcut", "shortcuts")
    } else {
        ("Key", "keys")
    };
    let mut table = new_table(&["#", heading, "Count", "Share"]);
    for (index, row) in rows.iter().enumerate() {
        table.add_row([
            (index + 1).to_string(),
            chord_label(&row.chord),
            row.count.to_string(),
            format!("{:.1}%", percentage(row.count, totals.presses)),
        ]);
    }
    println!("{table}");
    println!(
        "{} presses across {} {plural}, {}.",
        totals.presses, totals.distinct, filters.since.label
    );
    Ok(())
}

pub fn export(paths: &Paths, config: &Config, arguments: &ExportArgs) -> Result<()> {
    let scope = scope(&arguments.filters);
    let store = Store::open_readonly(&paths.database)?;
    let rows = match &store {
        Some(store) => store.most_used(scope, arguments.limit)?,
        None => Vec::new(),
    };
    let text = match arguments.format {
        ExportFormat::Json => to_json(&rows)?,
        ExportFormat::Csv => to_csv(&rows),
        ExportFormat::Html => {
            let period = arguments.filters.since.label.clone();
            report::render_page(store.as_ref(), config, scope.start_seconds, period)?
        }
    };
    write_text(&text, arguments.output.as_deref())
}

const fn scope(filters: &FilterArgs) -> Scope {
    Scope {
        start_seconds: filters.since.start_seconds,
        chords_only: filters.chords,
    }
}

fn to_json(rows: &[ChordCount]) -> Result<String> {
    let records: Vec<_> = rows
        .iter()
        .map(
            |row| serde_json::json!({ "shortcut": row.chord.canonical_name(), "count": row.count }),
        )
        .collect();
    Ok(serde_json::to_string_pretty(&records)? + "\n")
}

fn to_csv(rows: &[ChordCount]) -> String {
    let mut text = String::from("shortcut,count\n");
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
        assert_eq!(to_csv(&rows()), "shortcut,count\nCtrl+comma,4\n");
    }

    #[test]
    fn json_is_an_array_of_objects() {
        let value: serde_json::Value = serde_json::from_str(&to_json(&rows()).unwrap()).unwrap();
        assert_eq!(value[0]["shortcut"], "Ctrl+comma");
        assert_eq!(value[0]["count"], 4);
    }
}
