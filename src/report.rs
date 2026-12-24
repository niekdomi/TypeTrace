//! Rendering of stored counts for the reporting commands.

use std::collections::HashMap;
use std::io::Write;

use anyhow::{Context, Result};
use comfy_table::{Cell, ContentArrangement, Table, presets};
use jiff::{Span, Zoned};

use crate::cli::{ExportArgs, ExportFormat, FilterArgs, StatsArgs};
use crate::config::Config;
use crate::html;
use crate::keymap::{self, Interpreter};
use crate::paths::Paths;
use crate::store::{Scope, Store, TopRow};

/// Prints the most used keys or shortcuts as a table.
pub fn stats(paths: &Paths, config: &Config, args: &StatsArgs) -> Result<()> {
    let Some(store) = Store::open_readonly_if_exists(&paths.database)? else {
        println!("Nothing recorded yet. Start the daemon with `typetrace daemon`.");
        return Ok(());
    };
    let filters = &args.filters;
    let scope = scope(filters)?;
    let rows = store.top(&scope, args.limit)?;
    let summary = store.summary(&scope)?;
    let within = filters
        .app
        .as_ref()
        .map_or_else(String::new, |app| format!(" in apps matching {app:?}"));

    if rows.is_empty() {
        println!("Nothing recorded{within} in the last {}.", filters.since);
        if config.privacy.min_modifiers > 0 {
            println!(
                "Plain keys are not counted; set privacy.min_modifiers = 0 to count every key."
            );
        }
        return Ok(());
    }

    let show_app = filters.app.is_some();
    let mut table = Table::new();
    table.load_style(presets::UTF8_HORIZONTAL_ONLY);
    table.set_content_arrangement(ContentArrangement::Dynamic);

    let noun = if filters.chords { "Shortcut" } else { "Key" };
    let mut header = vec!["#", noun, "Count", "Share"];
    if show_app {
        header.insert(2, "App");
    }
    table.set_header(header);

    for (index, row) in rows.iter().enumerate() {
        let share = 100.0 * row.count as f64 / summary.total.max(1) as f64;
        let mut cells = vec![
            Cell::new(index + 1),
            Cell::new(label_for_view(row, filters.chords)),
            Cell::new(row.count),
            Cell::new(format!("{share:.1}%")),
        ];
        if show_app {
            cells.insert(2, Cell::new(&row.app));
        }
        table.add_row(cells);
    }

    println!("{table}");
    println!(
        "{} presses across {} distinct {}{within} in the last {}.",
        summary.total,
        summary.distinct,
        if filters.chords {
            "combinations"
        } else {
            "keys"
        },
        filters.since
    );
    Ok(())
}

/// Writes recorded counts in the requested format.
pub fn export(paths: &Paths, config: &Config, args: &ExportArgs) -> Result<()> {
    let scope = scope(&args.filters)?;
    let store = Store::open_readonly_if_exists(&paths.database)?;
    let rows = match &store {
        Some(store) => store.top(&scope, args.limit.unwrap_or(u32::MAX))?,
        None => Vec::new(),
    };

    let mut out = writer(args.output.as_deref())?;
    let written = match args.format {
        ExportFormat::Json => write_json(&mut out, &rows),
        ExportFormat::Jsonl => write_jsonl(&mut out, &rows),
        ExportFormat::Csv => write_delimited(&mut out, &rows, ','),
        ExportFormat::Tsv => write_delimited(&mut out, &rows, '\t'),
        ExportFormat::Markdown => write_markdown(&mut out, &rows),
        ExportFormat::Html => {
            let page = build_report(store.as_ref(), config, args, &scope, &rows)?;
            out.write_all(page.as_bytes())
        }
    };
    // A closed pipe, as when piping into `head`, is not a failure.
    written
        .and_then(|()| out.flush())
        .or_else(|err| match err.kind() {
            std::io::ErrorKind::BrokenPipe => Ok(()),
            _ => Err(err),
        })
        .context("writing export")?;

    if let Some(path) = &args.output {
        eprintln!("Wrote {} row(s) to {}", rows.len(), path.display());
    }
    Ok(())
}

/// The rows a set of command-line filters selects.
fn scope(filters: &FilterArgs) -> Result<Scope<'_>> {
    Ok(Scope {
        since: since_timestamp(&filters.since)?,
        app: filters.app.as_deref(),
        chords: filters.chords,
    })
}

/// Renders a row label, shortening bare keysym names in the per-key view.
fn label_for_view(row: &TopRow, chords: bool) -> String {
    if chords {
        row.label.clone()
    } else {
        keymap::display_label(&row.label)
    }
}

/// Collects everything the HTML report needs.
fn build_report(
    store: Option<&Store>,
    config: &Config,
    args: &ExportArgs,
    scope: &Scope,
    rows: &[TopRow],
) -> Result<String> {
    let mut report = html::Report {
        since: args.filters.since.clone(),
        app: args.filters.app.clone(),
        layout: "unknown".to_string(),
        generated: Zoned::now().strftime("%Y-%m-%d %H:%M").to_string(),
        total: 0,
        distinct: 0,
        keys: HashMap::new(),
        hours: [0; 24],
        days: Vec::new(),
        table_title: if scope.chords {
            "Most used combinations"
        } else {
            "Most used keys"
        }
        .to_string(),
        top: rows
            .iter()
            .map(|r| (label_for_view(r, scope.chords), r.count))
            .collect(),
    };

    if let Some(store) = store {
        let summary = store.summary(scope)?;
        report.total = summary.total;
        report.distinct = summary.distinct;
        if let Some(layout) = store.get_meta("layout")? {
            report.layout = layout;
        }
        let buckets = store.by_bucket(scope)?;
        for (bucket, count) in &buckets {
            report.hours[local_hour(*bucket)] += count;
        }
        report.days = daily_series(&buckets);
        for key in store.by_key(scope)? {
            report.keys.insert(
                key.key_code,
                html::KeyCell {
                    label: keymap::display_label(&key.symbol),
                    count: key.count,
                },
            );
        }
    }

    // Label the keys that were never pressed from the current layout.
    if let Ok(interpreter) = Interpreter::new(&config.capture) {
        for code in html::scancodes() {
            report.keys.entry(code).or_insert_with(|| html::KeyCell {
                label: keymap::display_label(&interpreter.label_for(code)),
                count: 0,
            });
        }
    }

    Ok(html::render(&report))
}

/// Groups buckets into local calendar days, filling gaps across the window.
fn daily_series(buckets: &[(i64, i64)]) -> Vec<html::DayBar> {
    use std::collections::BTreeMap;

    let mut totals: BTreeMap<jiff::civil::Date, i64> = BTreeMap::new();
    for (bucket, count) in buckets {
        if let Some(date) = local_date(*bucket) {
            *totals.entry(date).or_default() += count;
        }
    }

    let (Some(first), Some(last)) = (totals.keys().next(), totals.keys().next_back()) else {
        return Vec::new();
    };

    let mut days = Vec::new();
    let mut cursor = *first;
    while cursor <= *last {
        days.push(html::DayBar {
            label: cursor.strftime("%-d %b").to_string(),
            weekday: cursor.strftime("%a").to_string(),
            count: totals.get(&cursor).copied().unwrap_or(0),
        });
        let Ok(next) = cursor.tomorrow() else { break };
        cursor = next;
    }
    days
}

/// Converts an epoch-second bucket into a local calendar date.
fn local_date(bucket: i64) -> Option<jiff::civil::Date> {
    jiff::Timestamp::from_second(bucket)
        .ok()
        .map(|ts| ts.to_zoned(jiff::tz::TimeZone::system()).date())
}

/// Converts an epoch-second bucket into an hour of the local day.
fn local_hour(bucket: i64) -> usize {
    jiff::Timestamp::from_second(bucket)
        .ok()
        .map_or(0, |ts| {
            let hour = ts.to_zoned(jiff::tz::TimeZone::system()).hour();
            usize::try_from(hour).unwrap_or(0)
        })
        .min(23)
}

/// Opens the export destination, defaulting to standard output.
fn writer(output: Option<&std::path::Path>) -> Result<Box<dyn Write>> {
    match output {
        Some(path) => {
            let file = std::fs::File::create(path)
                .with_context(|| format!("creating {}", path.display()))?;
            Ok(Box::new(std::io::BufWriter::new(file)))
        }
        None => Ok(Box::new(std::io::BufWriter::new(std::io::stdout()))),
    }
}

/// Renders one row as a JSON object, omitting the app when it was not grouped.
fn as_json(row: &TopRow) -> serde_json::Value {
    serde_json::json!({
        "shortcut": row.label,
        "app": if row.app.is_empty() { None } else { Some(&row.app) },
        "count": row.count,
    })
}

/// Writes every row as a single JSON array.
fn write_json(out: &mut dyn Write, rows: &[TopRow]) -> std::io::Result<()> {
    let payload: Vec<_> = rows.iter().map(as_json).collect();
    let text = serde_json::to_string_pretty(&payload).expect("rows are serialisable");
    writeln!(out, "{text}")
}

/// Writes one JSON object per line.
fn write_jsonl(out: &mut dyn Write, rows: &[TopRow]) -> std::io::Result<()> {
    for row in rows {
        let text = serde_json::to_string(&as_json(row)).expect("rows are serialisable");
        writeln!(out, "{text}")?;
    }
    Ok(())
}

/// Writes a header row and one record per row, separated by `delimiter`.
fn write_delimited(out: &mut dyn Write, rows: &[TopRow], delimiter: char) -> std::io::Result<()> {
    writeln!(out, "shortcut{delimiter}app{delimiter}count")?;
    for row in rows {
        writeln!(
            out,
            "{}{delimiter}{}{delimiter}{}",
            escape_field(&row.label, delimiter),
            escape_field(&row.app, delimiter),
            row.count
        )?;
    }
    Ok(())
}

/// Writes a Markdown table.
fn write_markdown(out: &mut dyn Write, rows: &[TopRow]) -> std::io::Result<()> {
    writeln!(out, "| Shortcut | App | Count |")?;
    writeln!(out, "| --- | --- | ---: |")?;
    for row in rows {
        writeln!(
            out,
            "| {} | {} | {} |",
            escape_markdown(&row.label),
            escape_markdown(&row.app),
            row.count
        )?;
    }
    Ok(())
}

/// Converts a friendly duration such as `7d` into an absolute epoch second.
fn since_timestamp(input: &str) -> Result<i64> {
    let span: Span = input
        .parse()
        .with_context(|| format!("parsing duration {input:?}; try values like 7d, 12h, 30m"))?;
    let start = Zoned::now()
        .checked_sub(span)
        .with_context(|| format!("duration {input:?} is out of range"))?;
    Ok(start.timestamp().as_second())
}

/// Quotes a delimited field when it contains the delimiter, a quote or a newline.
fn escape_field(value: &str, delimiter: char) -> String {
    if value.contains([delimiter, '"', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// Escapes the characters that would break out of a Markdown table cell.
fn escape_markdown(value: &str) -> String {
    value.replace('\\', "\\\\").replace('|', "\\|")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_durations_resolve_into_the_past() {
        let now = Zoned::now().timestamp().as_second();
        let since = since_timestamp("7d").unwrap();
        assert!(since < now);
        assert!((now - since - 7 * 86_400).abs() <= 2);
    }

    #[test]
    fn invalid_durations_are_rejected() {
        assert!(since_timestamp("last tuesday").is_err());
    }

    fn rows() -> Vec<TopRow> {
        vec![
            TopRow {
                label: "Ctrl+c".into(),
                app: String::new(),
                count: 4,
            },
            TopRow {
                label: "Ctrl+|".into(),
                app: "code".into(),
                count: 2,
            },
        ]
    }

    fn rendered(f: fn(&mut dyn Write, &[TopRow]) -> std::io::Result<()>) -> String {
        let mut buf = Vec::new();
        f(&mut buf, &rows()).unwrap();
        String::from_utf8(buf).unwrap()
    }

    #[test]
    fn delimited_fields_are_quoted_only_when_needed() {
        assert_eq!(escape_field("Ctrl+c", ','), "Ctrl+c");
        assert_eq!(escape_field("a,b", ','), "\"a,b\"");
        assert_eq!(escape_field("a,b", '\t'), "a,b");
        assert_eq!(escape_field("a\tb", '\t'), "\"a\tb\"");
    }

    #[test]
    fn csv_and_tsv_share_a_header_and_differ_by_delimiter() {
        let mut csv = Vec::new();
        write_delimited(&mut csv, &rows(), ',').unwrap();
        let csv = String::from_utf8(csv).unwrap();
        assert!(csv.starts_with("shortcut,app,count\n"));
        assert!(csv.contains("Ctrl+c,,4\n"));

        let mut tsv = Vec::new();
        write_delimited(&mut tsv, &rows(), '\t').unwrap();
        assert!(String::from_utf8(tsv).unwrap().contains("Ctrl+c\t\t4\n"));
    }

    #[test]
    fn jsonl_writes_one_object_per_row() {
        let text = rendered(write_jsonl);
        assert_eq!(text.lines().count(), 2);
        for line in text.lines() {
            serde_json::from_str::<serde_json::Value>(line).unwrap();
        }
    }

    #[test]
    fn json_omits_the_app_when_rows_are_not_grouped_by_it() {
        let value: serde_json::Value = serde_json::from_str(&rendered(write_json)).unwrap();
        assert!(value[0]["app"].is_null());
        assert_eq!(value[1]["app"], "code");
    }

    #[test]
    fn markdown_escapes_pipes_so_the_table_survives() {
        let text = rendered(write_markdown);
        assert!(text.starts_with("| Shortcut | App | Count |\n"));
        assert!(text.contains("| Ctrl+\\| | code | 2 |"));
    }
}
