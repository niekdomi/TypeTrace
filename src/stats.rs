use std::fmt::Write as _;

use anyhow::{Context, Result};
use jiff::{Span, Zoned};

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
    let scope = scope(filters)?;
    let (rows, totals) = match Store::open_readonly(&paths.database)? {
        Some(store) => (
            store.most_used(scope, Some(arguments.limit))?,
            store.totals(scope)?,
        ),
        None => (Vec::new(), Totals::default()),
    };
    if rows.is_empty() {
        println!("Nothing recorded in the last {}.", filters.since);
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
        "{} presses across {} {plural} in the last {}.",
        totals.presses, totals.distinct, filters.since
    );
    Ok(())
}

pub fn export(paths: &Paths, config: &Config, arguments: &ExportArgs) -> Result<()> {
    let scope = scope(&arguments.filters)?;
    let store = Store::open_readonly(&paths.database)?;
    let rows = match &store {
        Some(store) => store.most_used(scope, arguments.limit)?,
        None => Vec::new(),
    };
    let text = match arguments.format {
        ExportFormat::Json => to_json(&rows)?,
        ExportFormat::Csv => to_csv(&rows),
        ExportFormat::Html => {
            let period = format!("Last {}", arguments.filters.since);
            report::render_page(store.as_ref(), config, scope.start_seconds, period)?
        }
    };
    write_text(&text, arguments.output.as_deref())
}

fn scope(filters: &FilterArgs) -> Result<Scope> {
    Ok(Scope {
        start_seconds: since_timestamp(&filters.since)?,
        chords_only: filters.chords,
    })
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

fn since_timestamp(duration: &str) -> Result<i64> {
    let span: Span = duration
        .parse()
        .with_context(|| format!("parsing duration {duration:?}; try values like 7d, 12h, 30m"))?;
    let start = Zoned::now()
        .checked_sub(span)
        .with_context(|| format!("duration {duration:?} is out of range"))?;
    Ok(start.timestamp().as_second())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Chord, Modifiers};

    #[test]
    fn friendly_durations_resolve_into_the_past() {
        let now = Zoned::now().timestamp().as_second();
        let since = since_timestamp("7d").unwrap();
        assert!((now - since - 7 * 86_400).abs() <= 2);
    }

    #[test]
    fn invalid_durations_are_rejected() {
        assert!(since_timestamp("last tuesday").is_err());
    }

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
