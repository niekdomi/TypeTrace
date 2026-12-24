mod html;
mod keyboard;

use std::collections::{BTreeMap, HashMap};
use std::io::IsTerminal;

use anyhow::{Result, bail};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

use crate::cli::ReportArgs;
use crate::config::Config;
use crate::keymap::{Interpreter, chord_label, key_label};
use crate::output::write_text;
use crate::paths::Paths;
use crate::period::Period;
use crate::store::{Scope, Store, Totals};

use html::{DayTotal, KeyCell, Report};
use keyboard::key_positions;

pub fn run(paths: &Paths, config: &Config, arguments: &ReportArgs) -> Result<()> {
    if arguments.output.is_none() && std::io::stdout().is_terminal() {
        bail!("the report is an HTML page; name a file with -o report.html");
    }
    let store = Store::open_readonly(&paths.database)?;
    let page = render_page(store.as_ref(), config, &arguments.since)?;
    write_text(&page, arguments.output.as_deref())
}

/// Collects the recorded counts and renders them as an HTML page.
///
/// # Arguments
/// * `store` - The database, or `None` when nothing has been recorded.
/// * `config` - Supplies the layout used to label keys that were never pressed.
/// * `period` - The period to report on.
///
/// # Returns
/// The complete HTML document.
fn render_page(store: Option<&Store>, config: &Config, period: &Period) -> Result<String> {
    let mut report = Report {
        period: period.label.clone(),
        layout_name: "unknown".to_string(),
        generated_at: Zoned::now().strftime("%Y-%m-%d %H:%M").to_string(),
        key_totals: Totals::default(),
        shortcut_totals: Totals::default(),
        keys: unpressed_keys(config),
        days: Vec::new(),
        shortcuts: Vec::new(),
    };

    if let Some(store) = store {
        let all_keys = Scope {
            start_seconds: period.start_seconds,
            shortcuts_only: false,
        };
        let shortcuts = Scope {
            start_seconds: period.start_seconds,
            shortcuts_only: true,
        };
        report.key_totals = store.totals(all_keys)?;
        report.shortcut_totals = store.totals(shortcuts)?;
        report.days = daily_totals(&store.hourly_totals(period.start_seconds)?);
        report.shortcuts = store
            .most_used(shortcuts, None)?
            .iter()
            .map(|row| (chord_label(&row.chord), row.count))
            .collect();
        for row in store.most_used(all_keys, None)? {
            let label = key_label(&row.chord.keysym_name);
            let count = row.count;
            report
                .keys
                .insert(row.chord.key_code, KeyCell { label, count });
        }
        if let Some(layout_name) = store.layout_name()? {
            report.layout_name = layout_name;
        }
    }
    Ok(html::render(&report))
}

fn unpressed_keys(config: &Config) -> HashMap<u16, KeyCell> {
    let Ok(interpreter) = Interpreter::new(&config.capture) else {
        return HashMap::new();
    };
    key_positions()
        .iter()
        .map(|position| {
            let label = key_label(&interpreter.unshifted_keysym_name(position.key_code));
            (position.key_code, KeyCell { label, count: 0 })
        })
        .collect()
}

/// Sums hourly counts per day in the local time zone.
///
/// # Arguments
/// * `hourly_totals` - Pairs of bucket start and press count, in any order.
///
/// # Returns
/// Every day from the first to the last with presses, including empty ones.
fn daily_totals(hourly_totals: &[(i64, i64)]) -> Vec<DayTotal> {
    let mut count_by_date: BTreeMap<Date, i64> = BTreeMap::new();
    for (bucket_start, count) in hourly_totals {
        if let Ok(timestamp) = Timestamp::from_second(*bucket_start) {
            let date = timestamp.to_zoned(TimeZone::system()).date();
            *count_by_date.entry(date).or_default() += count;
        }
    }
    let (Some((&first, _)), Some((&last, _))) = (
        count_by_date.first_key_value(),
        count_by_date.last_key_value(),
    ) else {
        return Vec::new();
    };
    first
        .series(jiff::Span::new().days(1))
        .take_while(|date| *date <= last)
        .map(|date| DayTotal {
            date: date.strftime("%-d %b").to_string(),
            count: count_by_date.get(&date).copied().unwrap_or(0),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_without_presses_are_filled_in() {
        let day_seconds = 86_400;
        let days = daily_totals(&[(0, 2), (3600, 3), (3 * day_seconds, 4)]);
        let counts: Vec<i64> = days.iter().map(|day| day.count).collect();
        assert_eq!(counts, [5, 0, 0, 4]);
    }
}
