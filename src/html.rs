use std::collections::HashMap;
use std::fmt::Write as _;

use crate::keyboard::{BOARD_HEIGHT, BOARD_WIDTH, key_positions};
use crate::store::Totals;

pub struct KeyCell {
    pub label: String,
    pub count: i64,
}

pub struct DayTotal {
    pub date: String,
    pub count: i64,
}

pub struct Report {
    pub period: String,
    pub layout_name: String,
    pub generated_at: String,
    pub key_totals: Totals,
    pub shortcut_totals: Totals,
    pub keys: HashMap<u16, KeyCell>,
    pub days: Vec<DayTotal>,
    pub shortcuts: Vec<(String, i64)>,
}

const HEAT_COLORS: [&str; 8] = [
    "#cde2fb", "#b7d3f6", "#9ec5f4", "#86b6ef", "#5598e7", "#3987e5", "#256abf", "#0d366b",
];
const FIRST_DARK_COLOR: usize = 6;

const PIXELS_PER_KEY: f64 = 54.0;
const KEY_GAP: f64 = 5.0;
const MAX_LABEL_LENGTH: usize = 7;
const MAX_DATE_LABELS: usize = 12;

const TEMPLATE: &str = include_str!("assets/report.html");
const STYLE: &str = include_str!("assets/report.css");

/// Renders the report as one HTML page that loads nothing from elsewhere.
///
/// # Arguments
/// * `report` - The figures to show; its text is escaped here.
///
/// # Returns
/// The complete HTML document.
pub fn render(report: &Report) -> String {
    let content = [
        summary_section(report),
        keyboard_section(report),
        days_section(&report.days),
        shortcuts_section(report),
    ]
    .concat();

    TEMPLATE
        .replace("{{style}}", STYLE)
        .replace("{{period}}", &escape(&report.period))
        .replace("{{layout}}", &escape(&report.layout_name))
        .replace("{{generated}}", &escape(&report.generated_at))
        .replace("{{content}}", &content)
}

fn summary_section(report: &Report) -> String {
    let busiest_key = report
        .keys
        .values()
        .filter(|key| key.count > 0)
        .max_by_key(|key| key.count);
    let (busiest_label, busiest_note) = busiest_key.map_or_else(
        || ("\u{2014}".to_string(), String::new()),
        |key| (key.label.clone(), presses(key.count)),
    );

    let figures = [
        (
            "Key presses",
            group_digits(report.key_totals.presses),
            format!("{} different keys", report.key_totals.distinct),
        ),
        (
            "Shortcut presses",
            group_digits(report.shortcut_totals.presses),
            format!("{} different shortcuts", report.shortcut_totals.distinct),
        ),
        ("Busiest key", busiest_label, busiest_note),
    ];
    let mut section = String::from("<ul class=\"stats\">\n");
    for (label, value, note) in figures {
        let _ = writeln!(
            section,
            "<li class=\"stat\"><span class=\"stat__label\">{label}</span>\
             <span class=\"stat__value\">{}</span>\
             <span class=\"stat__note\">{}</span></li>",
            escape(&value),
            escape(&note)
        );
    }
    section + "</ul>\n"
}

fn keyboard_section(report: &Report) -> String {
    let highest_count = report.keys.values().map(|key| key.count).max().unwrap_or(0);
    let mut section = format!(
        "<section class=\"card\">\n\
         <h2 class=\"card__title\">Keys by press count</h2>\n\
         <div class=\"scroll\"><svg class=\"board\" viewBox=\"0 0 {} {}\" role=\"list\" \
         aria-label=\"Keyboard heatmap\">\n",
        BOARD_WIDTH * PIXELS_PER_KEY,
        BOARD_HEIGHT * PIXELS_PER_KEY
    );

    for position in key_positions() {
        let key = report.keys.get(&position.key_code);
        let count = key.map_or(0, |key| key.count);
        let label = key.map_or("", |key| key.label.as_str());
        let (class, fill) = match heat_level(count, highest_count) {
            None => ("key key--empty", "var(--key-empty)"),
            Some(level) if level >= FIRST_DARK_COLOR => ("key key--dark", HEAT_COLORS[level]),
            Some(level) => ("key", HEAT_COLORS[level]),
        };

        let x = position.x.mul_add(PIXELS_PER_KEY, KEY_GAP / 2.0);
        let y = position.y.mul_add(PIXELS_PER_KEY, KEY_GAP / 2.0);
        let width = position.width.mul_add(PIXELS_PER_KEY, -KEY_GAP);
        let height = position.height.mul_add(PIXELS_PER_KEY, -KEY_GAP);
        let _ = writeln!(
            section,
            "<g class=\"{class}\" role=\"listitem\"><title>{}: {}</title>\
             <rect class=\"key__cap\" x=\"{x:.1}\" y=\"{y:.1}\" width=\"{width:.1}\" \
             height=\"{height:.1}\" rx=\"7\" fill=\"{fill}\"/>\
             <text class=\"key__label\" x=\"{:.1}\" y=\"{:.1}\">{}</text></g>",
            escape(label),
            presses(count),
            x + width / 2.0,
            y + height / 2.0,
            escape(&shorten(label))
        );
    }

    section.push_str("</svg></div>\n<p class=\"legend\">0 <span class=\"legend__ramp\">");
    for color in HEAT_COLORS {
        let _ = write!(section, "<span style=\"background:{color}\"></span>");
    }
    let _ = writeln!(
        section,
        "</span> {} presses per key, square-root scale</p>\n</section>",
        group_digits(highest_count)
    );
    section
}

fn days_section(days: &[DayTotal]) -> String {
    if days.len() < 2 {
        return String::new();
    }
    let highest_count = days.iter().map(|day| day.count).max().unwrap_or(0);
    let label_interval = days.len().div_ceil(MAX_DATE_LABELS);

    let mut section = String::from(
        "<section class=\"card\">\n<h2 class=\"card__title\">Presses per day</h2>\n\
         <div class=\"bars\" role=\"list\">\n",
    );
    for (index, day) in days.iter().enumerate() {
        let date_label = if index.is_multiple_of(label_interval) {
            &day.date
        } else {
            ""
        };
        let _ = writeln!(
            section,
            "<div class=\"bar\" role=\"listitem\" title=\"{}: {}\">\
             <div class=\"bar__track\"><div class=\"bar__fill\" style=\"height:{:.2}%\"></div></div>\
             <span class=\"bar__date\">{}</span></div>",
            escape(&day.date),
            presses(day.count),
            percentage(day.count, highest_count),
            escape(date_label)
        );
    }
    section + "</div>\n</section>\n"
}

fn shortcuts_section(report: &Report) -> String {
    let mut section = String::from(
        "<section class=\"card\">\n<h2 class=\"card__title\">Most used shortcuts</h2>\n",
    );
    if report.shortcuts.is_empty() {
        return section + "<p class=\"empty\">No shortcuts recorded.</p>\n</section>\n";
    }

    section.push_str(
        "<div class=\"scroll\"><table class=\"table\">\n\
         <thead><tr><th scope=\"col\">Shortcut</th>\
         <th scope=\"col\" class=\"table__number\">Presses</th>\
         <th scope=\"col\" class=\"table__number\">Share</th></tr></thead>\n<tbody>\n",
    );
    for (label, count) in &report.shortcuts {
        let _ = writeln!(
            section,
            "<tr><th scope=\"row\" class=\"table__shortcut\">{}</th>\
             <td class=\"table__number\">{}</td>\
             <td class=\"table__number\">{:.1}%</td></tr>",
            escape(label),
            group_digits(*count),
            percentage(*count, report.shortcut_totals.presses)
        );
    }
    section + "</tbody>\n</table></div>\n</section>\n"
}

pub fn percentage(part: i64, total: i64) -> f64 {
    100.0 * part as f64 / total.max(1) as f64
}

/// Picks a heatmap color on a square-root scale, as few keys get most presses.
///
/// # Arguments
/// * `count` - Presses of the key to color.
/// * `highest_count` - Presses of the busiest key.
///
/// # Returns
/// An index into [`HEAT_COLORS`], or `None` for a key that was never pressed.
fn heat_level(count: i64, highest_count: i64) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let level_count = 8;
    (1..=level_count)
        .position(|level| count * level_count * level_count <= highest_count * level * level)
}

fn shorten(label: &str) -> String {
    if label.chars().count() <= MAX_LABEL_LENGTH {
        return label.to_string();
    }
    label
        .chars()
        .take(MAX_LABEL_LENGTH - 1)
        .chain(['\u{2026}'])
        .collect()
}

fn presses(count: i64) -> String {
    format!("{} presses", group_digits(count))
}

fn group_digits(count: i64) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('\u{202f}');
        }
        grouped.push(digit);
    }
    grouped
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_shows_escaped_labels_and_fills_every_placeholder() {
        let page = render(&Report {
            period: "last 7d".into(),
            layout_name: "us".into(),
            generated_at: "now".into(),
            key_totals: Totals {
                presses: 1500,
                distinct: 1,
            },
            shortcut_totals: Totals {
                presses: 3,
                distinct: 1,
            },
            keys: HashMap::from([(
                51,
                KeyCell {
                    label: "<".into(),
                    count: 1500,
                },
            )]),
            days: Vec::new(),
            shortcuts: vec![("Ctrl+<".into(), 3)],
        });
        assert!(!page.contains("{{"));
        assert!(page.contains("<title>&lt;: 1\u{202f}500 presses</title>"));
        assert!(page.contains("Ctrl+&lt;"));
    }

    #[test]
    fn heat_levels_span_every_color() {
        assert_eq!(heat_level(0, 100), None);
        assert_eq!(heat_level(1, 100), Some(0));
        assert_eq!(heat_level(25, 100), Some(3));
        assert_eq!(heat_level(100, 100), Some(HEAT_COLORS.len() - 1));
    }
}
