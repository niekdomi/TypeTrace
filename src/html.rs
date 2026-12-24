//! Rendering of a self-contained HTML report with a keyboard heatmap.

use std::fmt::Write as _;

/// One key on the rendered keyboard.
pub struct KeyCell {
    pub label: String,
    pub count: i64,
}

/// One day of activity.
pub struct DayBar {
    pub label: String,
    pub weekday: String,
    pub count: i64,
}

/// Everything the report needs to render.
pub struct Report {
    pub since: String,
    pub app: Option<String>,
    pub layout: String,
    pub generated: String,
    pub total: i64,
    pub distinct: i64,
    /// Indexed by evdev scancode.
    pub keys: std::collections::HashMap<u16, KeyCell>,
    /// Press totals for local hours 0..24.
    pub hours: [i64; 24],
    /// Press totals per local day, oldest first.
    pub days: Vec<DayBar>,
    /// Heading for the table view.
    pub table_title: String,
    /// Table rows, as (name, count).
    pub top: Vec<(String, i64)>,
}

/// Position of one key on an ISO 105-key board, in key units.
struct Slot {
    code: u16,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Slot {
    /// Horizontal centre of the key, in key units.
    const fn centre(&self) -> f64 {
        self.x + self.w / 2.0
    }

    /// The row this key belongs to, for the row-usage breakdown.
    fn row(&self) -> Row {
        match self.y {
            y if y < 1.0 => Row::Function,
            y if y < 2.0 => Row::Number,
            y if y < 3.0 => Row::Top,
            y if y < 4.0 => Row::Home,
            y if y < 5.0 => Row::Bottom,
            _ => Row::Space,
        }
    }

    /// Which hand reaches this key when touch typing, for alphanumeric keys.
    fn hand(&self) -> Option<Hand> {
        if matches!(self.row(), Row::Function | Row::Space) {
            return None;
        }
        Some(if self.centre() < HAND_SPLIT {
            Hand::Left
        } else {
            Hand::Right
        })
    }
}

/// Keyboard rows, coarse enough to be meaningful across layouts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Function,
    Number,
    Top,
    Home,
    Bottom,
    Space,
}

impl Row {
    /// Display order; [`Stats::rows`] is indexed by position in this list.
    const ORDER: [Self; 6] = [
        Self::Number,
        Self::Top,
        Self::Home,
        Self::Bottom,
        Self::Space,
        Self::Function,
    ];

    fn index(self) -> usize {
        Self::ORDER
            .iter()
            .position(|row| *row == self)
            .unwrap_or_default()
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Function => "Function row",
            Self::Number => "Number row",
            Self::Top => "Top row",
            Self::Home => "Home row",
            Self::Bottom => "Bottom row",
            Self::Space => "Space & modifiers",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hand {
    Left,
    Right,
}

/// Column at which the left hand gives way to the right when touch typing.
const HAND_SPLIT: f64 = 6.4;

const fn slot(code: u16, x: f64, y: f64, w: f64) -> Slot {
    Slot {
        code,
        x,
        y,
        w,
        h: 1.0,
    }
}

/// The physical geometry, keyed by scancode so it never depends on the layout.
const BOARD: &[Slot] = &[
    slot(1, 0.0, 0.0, 1.0),
    slot(59, 2.0, 0.0, 1.0),
    slot(60, 3.0, 0.0, 1.0),
    slot(61, 4.0, 0.0, 1.0),
    slot(62, 5.0, 0.0, 1.0),
    slot(63, 6.5, 0.0, 1.0),
    slot(64, 7.5, 0.0, 1.0),
    slot(65, 8.5, 0.0, 1.0),
    slot(66, 9.5, 0.0, 1.0),
    slot(67, 11.0, 0.0, 1.0),
    slot(68, 12.0, 0.0, 1.0),
    slot(87, 13.0, 0.0, 1.0),
    slot(88, 14.0, 0.0, 1.0),
    slot(41, 0.0, 1.25, 1.0),
    slot(2, 1.0, 1.25, 1.0),
    slot(3, 2.0, 1.25, 1.0),
    slot(4, 3.0, 1.25, 1.0),
    slot(5, 4.0, 1.25, 1.0),
    slot(6, 5.0, 1.25, 1.0),
    slot(7, 6.0, 1.25, 1.0),
    slot(8, 7.0, 1.25, 1.0),
    slot(9, 8.0, 1.25, 1.0),
    slot(10, 9.0, 1.25, 1.0),
    slot(11, 10.0, 1.25, 1.0),
    slot(12, 11.0, 1.25, 1.0),
    slot(13, 12.0, 1.25, 1.0),
    slot(14, 13.0, 1.25, 2.0),
    slot(15, 0.0, 2.25, 1.5),
    slot(16, 1.5, 2.25, 1.0),
    slot(17, 2.5, 2.25, 1.0),
    slot(18, 3.5, 2.25, 1.0),
    slot(19, 4.5, 2.25, 1.0),
    slot(20, 5.5, 2.25, 1.0),
    slot(21, 6.5, 2.25, 1.0),
    slot(22, 7.5, 2.25, 1.0),
    slot(23, 8.5, 2.25, 1.0),
    slot(24, 9.5, 2.25, 1.0),
    slot(25, 10.5, 2.25, 1.0),
    slot(26, 11.5, 2.25, 1.0),
    slot(27, 12.5, 2.25, 1.25),
    Slot {
        code: 28,
        x: 13.75,
        y: 2.25,
        w: 1.25,
        h: 2.0,
    },
    slot(58, 0.0, 3.25, 1.75),
    slot(30, 1.75, 3.25, 1.0),
    slot(31, 2.75, 3.25, 1.0),
    slot(32, 3.75, 3.25, 1.0),
    slot(33, 4.75, 3.25, 1.0),
    slot(34, 5.75, 3.25, 1.0),
    slot(35, 6.75, 3.25, 1.0),
    slot(36, 7.75, 3.25, 1.0),
    slot(37, 8.75, 3.25, 1.0),
    slot(38, 9.75, 3.25, 1.0),
    slot(39, 10.75, 3.25, 1.0),
    slot(40, 11.75, 3.25, 1.0),
    slot(43, 12.75, 3.25, 1.0),
    slot(42, 0.0, 4.25, 1.25),
    slot(86, 1.25, 4.25, 1.0),
    slot(44, 2.25, 4.25, 1.0),
    slot(45, 3.25, 4.25, 1.0),
    slot(46, 4.25, 4.25, 1.0),
    slot(47, 5.25, 4.25, 1.0),
    slot(48, 6.25, 4.25, 1.0),
    slot(49, 7.25, 4.25, 1.0),
    slot(50, 8.25, 4.25, 1.0),
    slot(51, 9.25, 4.25, 1.0),
    slot(52, 10.25, 4.25, 1.0),
    slot(53, 11.25, 4.25, 1.0),
    slot(54, 12.25, 4.25, 2.75),
    slot(29, 0.0, 5.25, 1.25),
    slot(125, 1.25, 5.25, 1.25),
    slot(56, 2.5, 5.25, 1.25),
    slot(57, 3.75, 5.25, 6.25),
    slot(100, 10.0, 5.25, 1.25),
    slot(126, 11.25, 5.25, 1.25),
    slot(127, 12.5, 5.25, 1.25),
    slot(97, 13.75, 5.25, 1.25),
];

/// Every scancode the rendered board has a position for.
pub fn scancodes() -> impl Iterator<Item = u16> {
    BOARD.iter().map(|slot| slot.code)
}

/// Sequential blue ramp, step 100 to 700, lightest to darkest.
const RAMP: [&str; 8] = [
    "#cde2fb", "#b7d3f6", "#9ec5f4", "#86b6ef", "#5598e7", "#3987e5", "#256abf", "#0d366b",
];

/// Ramp index from which key labels switch to light ink.
///
/// Chosen by contrast measurement rather than by eye: this cut keeps every
/// label at or above 5.39:1 against its own key cap.
const RAMP_DARK_FROM: usize = 6;

/// Size of one key unit in SVG user units, and the gap between key caps.
const UNIT: f64 = 54.0;
const GAP: f64 = 5.0;

/// Extent of the rendered board, in key units.
const BOARD_WIDTH: f64 = 15.0;
const BOARD_HEIGHT: f64 = 6.25;

/// The page shell, styles and behaviour, embedded at compile time.
const TEMPLATE: &str = include_str!("assets/report.html");
const STYLE: &str = include_str!("assets/report.css");
const SCRIPT: &str = include_str!("assets/report.js");

/// Renders the complete report as a single self-contained HTML document.
pub fn render(report: &Report) -> String {
    let stats = Stats::from(report);

    let mut body = String::new();
    section_summary(&mut body, report, &stats);
    section_keyboard(&mut body, report, &stats);
    section_days(&mut body, report);
    section_hours(&mut body, report, &stats);
    section_distribution(&mut body, &stats);
    section_table(&mut body, report);

    TEMPLATE
        .replace(
            "{{title}}",
            &format!("typetrace \u{b7} {}", escape(&report.since)),
        )
        .replace("{{style}}", STYLE)
        .replace("{{script}}", SCRIPT)
        .replace("{{header}}", &header(report))
        .replace("{{content}}", &body)
        .replace("{{footer}}", &footer(report))
}

/// Derived figures the report needs in more than one place.
struct Stats {
    max_key: i64,
    busiest_hour: Option<usize>,
    /// Press totals per row, in [`Row::ORDER`].
    rows: [i64; 6],
    left: i64,
    right: i64,
}

impl Stats {
    fn from(report: &Report) -> Self {
        let mut rows = [0; 6];
        let (mut left, mut right) = (0, 0);

        for slot in BOARD {
            let Some(count) = report.keys.get(&slot.code).map(|k| k.count) else {
                continue;
            };
            rows[slot.row().index()] += count;
            match slot.hand() {
                Some(Hand::Left) => left += count,
                Some(Hand::Right) => right += count,
                None => {}
            }
        }

        Self {
            max_key: report.keys.values().map(|k| k.count).max().unwrap_or(0),
            busiest_hour: busiest_hour(&report.hours),
            rows,
            left,
            right,
        }
    }
}

/// The hour of the day with the most presses, if anything was recorded.
fn busiest_hour(hours: &[i64; 24]) -> Option<usize> {
    let (hour, count) = hours.iter().enumerate().max_by_key(|(_, count)| **count)?;
    (*count > 0).then_some(hour)
}

/// The page header.
fn header(report: &Report) -> String {
    let scope = report.app.as_ref().map_or_else(String::new, |app| {
        format!(" \u{b7} apps matching \u{201c}{}\u{201d}", escape(app))
    });
    format!(
        "<h1 class=\"title\">Keyboard activity</h1>\n\
         <p class=\"subtitle\">Last {}{} \u{b7} {} layout</p>",
        escape(&report.since),
        scope,
        escape(&report.layout)
    )
}

/// The page footer.
fn footer(report: &Report) -> String {
    format!(
        "<p>Generated {} by typetrace. Counts are aggregated per hour; \
         keystroke order is never recorded.</p>",
        escape(&report.generated)
    )
}

/// Headline figures.
fn section_summary(out: &mut String, report: &Report, stats: &Stats) {
    let busiest_key = report
        .keys
        .values()
        .filter(|k| k.count > 0)
        .max_by_key(|k| k.count)
        .map(|k| (escape(&k.label), group_digits(k.count)));

    let _ = write!(
        out,
        "<section class=\"section\" aria-labelledby=\"summary-heading\">\n\
         <h2 id=\"summary-heading\" class=\"visually-hidden\">Summary</h2>\n\
         <ul class=\"stats\" role=\"list\">"
    );
    stat(out, "Presses recorded", &group_digits(report.total), None);
    stat(out, "Distinct keys", &group_digits(report.distinct), None);
    match busiest_key {
        Some((label, count)) => stat(
            out,
            "Busiest key",
            &label,
            Some(&format!("{count} presses")),
        ),
        None => stat(out, "Busiest key", "\u{2014}", None),
    }
    match stats.busiest_hour {
        Some(hour) => stat(
            out,
            "Busiest hour",
            &format!("{hour:02}:00"),
            Some(&format!("{} presses", group_digits(report.hours[hour]))),
        ),
        None => stat(out, "Busiest hour", "\u{2014}", None),
    }
    out.push_str("</ul>\n</section>\n");
}

/// One headline figure.
fn stat(out: &mut String, label: &str, value: &str, note: Option<&str>) {
    let note = note
        .map(|note| format!("<span class=\"stat__note\">{}</span>", escape(note)))
        .unwrap_or_default();
    let _ = write!(
        out,
        "<li class=\"stat\"><span class=\"stat__label\">{}</span>\
         <span class=\"stat__value\">{value}</span>{note}</li>",
        escape(label)
    );
}

/// The keyboard heatmap.
fn section_keyboard(out: &mut String, report: &Report, stats: &Stats) {
    out.push_str(
        "<section class=\"section card\" aria-labelledby=\"keys-heading\">\n\
         <h2 id=\"keys-heading\" class=\"card__title\">Keys by press count</h2>\n\
         <figure class=\"figure\">\n",
    );
    keyboard_svg(out, report, stats.max_key);
    legend(out, stats.max_key);
    out.push_str("</figure>\n</section>\n");
}

/// Draws the keyboard, one group per physical key.
fn keyboard_svg(out: &mut String, report: &Report, max: i64) {
    let width = BOARD_WIDTH * UNIT;
    let height = BOARD_HEIGHT * UNIT;
    let _ = writeln!(
        out,
        "<div class=\"board\"><svg class=\"board__svg\" viewBox=\"0 0 {width} {height}\" \
         role=\"img\" aria-label=\"Keyboard heatmap. The table below lists the same counts.\">"
    );

    for slot in BOARD {
        let cell = report.keys.get(&slot.code);
        let count = cell.map_or(0, |cell| cell.count);
        let label = cell.map(|cell| cell.label.as_str()).unwrap_or_default();
        let step = (count > 0 && max > 0).then(|| ramp_index(count, max));

        let x = slot.x.mul_add(UNIT, GAP / 2.0);
        let y = slot.y.mul_add(UNIT, GAP / 2.0);
        let w = slot.w.mul_add(UNIT, -GAP);
        let h = slot.h.mul_add(UNIT, -GAP);

        let class = match step {
            None => "key key--empty".to_string(),
            Some(index) if index >= RAMP_DARK_FROM => "key key--dark".to_string(),
            Some(_) => "key".to_string(),
        };
        let fill = step.map_or("var(--key-empty)", |index| RAMP[index]);

        let _ = writeln!(
            out,
            "<g class=\"{class}\" data-tip=\"{} \u{2014} {} presses\" tabindex=\"0\" role=\"listitem\">\
             <rect class=\"key__cap\" x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" \
             rx=\"7\" fill=\"{fill}\"/>\
             <text class=\"key__label\" x=\"{:.1}\" y=\"{:.1}\">{}</text></g>",
            escape(label),
            group_digits(count),
            x + w / 2.0,
            y + h / 2.0,
            escape(&shorten(label))
        );
    }
    out.push_str("</svg></div>\n");
}

/// The sequential scale legend.
fn legend(out: &mut String, max: i64) {
    out.push_str("<figcaption class=\"legend\"><span class=\"legend__label\">0</span>");
    out.push_str("<span class=\"legend__ramp\" aria-hidden=\"true\">");
    for step in RAMP {
        let _ = write!(out, "<span style=\"background:{step}\"></span>");
    }
    let _ = write!(
        out,
        "</span><span class=\"legend__label\">{}</span>\
         <span class=\"legend__note\">presses per key, square-root scale</span></figcaption>",
        group_digits(max)
    );
}

/// Daily activity over the window.
fn section_days(out: &mut String, report: &Report) {
    if report.days.len() < 2 {
        return;
    }
    let max = report.days.iter().map(|day| day.count).max().unwrap_or(0);
    let step = (report.days.len() / 12).max(1);

    out.push_str(
        "<section class=\"section card\" aria-labelledby=\"days-heading\">\n\
         <h2 id=\"days-heading\" class=\"card__title\">Presses per day</h2>\n\
         <figure class=\"figure\"><div class=\"bars bars--days\" role=\"list\">",
    );
    for (index, day) in report.days.iter().enumerate() {
        let pct = percent(day.count, max);
        let tick = if index % step == 0 {
            day.label.as_str()
        } else {
            ""
        };
        let _ = write!(
            out,
            "<div class=\"bar\" role=\"listitem\" tabindex=\"0\" \
             data-tip=\"{} {} \u{2014} {} presses\">\
             <div class=\"bar__track\"><div class=\"bar__fill\" style=\"height:{pct:.2}%\"></div></div>\
             <span class=\"bar__tick\">{}</span></div>",
            escape(&day.weekday),
            escape(&day.label),
            group_digits(day.count),
            escape(tick)
        );
    }
    out.push_str("</div></figure>\n</section>\n");
}

/// Hour-of-day profile.
fn section_hours(out: &mut String, report: &Report, stats: &Stats) {
    let max = report.hours.iter().copied().max().unwrap_or(0);
    out.push_str(
        "<section class=\"section card\" aria-labelledby=\"hours-heading\">\n\
         <h2 id=\"hours-heading\" class=\"card__title\">Presses by hour of day</h2>\n\
         <figure class=\"figure\"><div class=\"bars bars--hours\" role=\"list\">",
    );
    for (hour, count) in report.hours.iter().enumerate() {
        let pct = percent(*count, max);
        let peak = if stats.busiest_hour == Some(hour) {
            " bar--peak"
        } else {
            ""
        };
        let tick = if hour % 6 == 0 {
            format!("{hour:02}")
        } else {
            String::new()
        };
        let _ = write!(
            out,
            "<div class=\"bar{peak}\" role=\"listitem\" tabindex=\"0\" \
             data-tip=\"{hour:02}:00 \u{2014} {} presses\">\
             <div class=\"bar__track\"><div class=\"bar__fill\" style=\"height:{pct:.2}%\"></div></div>\
             <span class=\"bar__tick\">{tick}</span></div>",
            group_digits(*count)
        );
    }
    out.push_str("</div></figure>\n</section>\n");
}

/// Row usage and hand balance.
fn section_distribution(out: &mut String, stats: &Stats) {
    let row_total: i64 = stats.rows.iter().sum();
    let hand_total = stats.left + stats.right;
    if row_total == 0 {
        return;
    }

    out.push_str(
        "<section class=\"section grid\" aria-labelledby=\"dist-heading\">\n\
         <h2 id=\"dist-heading\" class=\"visually-hidden\">Distribution</h2>\n\
         <div class=\"card\"><h3 class=\"card__title\">Row usage</h3><dl class=\"meters\">",
    );
    for (row, count) in Row::ORDER.iter().zip(&stats.rows) {
        let pct = percent(*count, row_total);
        let _ = write!(
            out,
            "<div class=\"meter\" tabindex=\"0\" data-tip=\"{} \u{2014} {} presses\">\
             <dt class=\"meter__label\">{}</dt>\
             <dd class=\"meter__value\">{pct:.0}%</dd>\
             <div class=\"meter__track\"><div class=\"meter__fill\" style=\"width:{pct:.2}%\"></div></div>\
             </div>",
            escape(row.label()),
            group_digits(*count),
            escape(row.label())
        );
    }
    out.push_str("</dl></div>\n");

    let left_pct = percent(stats.left, hand_total);
    let _ = write!(
        out,
        "<div class=\"card\"><h3 class=\"card__title\">Hand balance</h3>\
         <div class=\"balance\" tabindex=\"0\" data-tip=\"Left {} \u{2014} right {}\">\
         <div class=\"balance__figures\">\
         <span class=\"balance__side\"><span class=\"balance__caption\">Left</span>\
         <span class=\"balance__figure\">{left_pct:.0}%</span></span>\
         <span class=\"balance__side balance__side--right\"><span class=\"balance__caption\">Right</span>\
         <span class=\"balance__figure\">{:.0}%</span></span></div>\
         <div class=\"balance__bar\"><div class=\"balance__left\" style=\"width:{left_pct:.2}%\"></div></div>\
         <div class=\"balance__ends\"><span>{} presses</span><span>{} presses</span></div>\
         </div>\
         <p class=\"card__note\">Letters, numbers and punctuation only; space, \
         modifiers and function keys are excluded.</p></div>\n</section>\n",
        group_digits(stats.left),
        group_digits(stats.right),
        100.0 - left_pct,
        group_digits(stats.left),
        group_digits(stats.right)
    );
}

/// The table view of the underlying counts.
fn section_table(out: &mut String, report: &Report) {
    let _ = write!(
        out,
        "<section class=\"section card\" aria-labelledby=\"table-heading\">\n\
         <h2 id=\"table-heading\" class=\"card__title\">{}</h2>\n",
        escape(&report.table_title)
    );
    if report.top.is_empty() {
        out.push_str("<p class=\"empty\">Nothing recorded in this window.</p>\n</section>\n");
        return;
    }

    out.push_str(
        "<div class=\"table-wrap\"><table class=\"table\">\n\
         <thead><tr><th scope=\"col\">Key</th>\
         <th scope=\"col\" class=\"table__num\">Presses</th>\
         <th scope=\"col\" class=\"table__num\">Share</th></tr></thead>\n<tbody>\n",
    );
    for (name, count) in &report.top {
        let share = percent(*count, report.total);
        let _ = writeln!(
            out,
            "<tr><th scope=\"row\" class=\"table__key\">{}</th>\
             <td class=\"table__num\">{}</td>\
             <td class=\"table__num\">{share:.1}%</td></tr>",
            escape(name),
            group_digits(*count)
        );
    }
    out.push_str("</tbody>\n</table></div>\n</section>\n");
}

/// A percentage, guarding against an empty denominator.
fn percent(value: i64, total: i64) -> f64 {
    if total <= 0 {
        0.0
    } else {
        100.0 * value as f64 / total as f64
    }
}

/// Maps a count onto a ramp step, square-rooted because key use is heavily skewed.
///
/// The step is clamped into `1..=RAMP.len()` while still a float, so the
/// narrowing conversion below is exact and non-negative by construction.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped into range before conversion"
)]
fn ramp_index(count: i64, max: i64) -> usize {
    let steps = RAMP.len();
    let fraction = (count as f64 / max as f64).sqrt();
    let step = (fraction * steps as f64).ceil().clamp(1.0, steps as f64);
    step as usize - 1
}

/// Shortens a long key label so it fits inside a key.
fn shorten(label: &str) -> String {
    match label {
        other if other.chars().count() > 7 => {
            other.chars().take(6).collect::<String>() + "\u{2026}"
        }
        other => other.to_string(),
    }
}

/// Groups thousands with thin spaces for readability.
fn group_digits(value: i64) -> String {
    let digits = value.abs().to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(ch);
    }
    if value < 0 { format!("-{out}") } else { out }
}

/// Escapes text for inclusion in HTML.
fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_report() -> Report {
        Report {
            since: "7d".into(),
            app: None,
            layout: "us".into(),
            generated: "now".into(),
            total: 0,
            distinct: 0,
            keys: std::collections::HashMap::new(),
            hours: [0; 24],
            days: Vec::new(),
            table_title: "Most used keys".into(),
            top: Vec::new(),
        }
    }

    #[test]
    fn every_placeholder_is_filled_and_the_script_is_embedded() {
        let page = render(&empty_report());
        assert!(!page.contains("{{"), "unfilled placeholder in the template");
        assert!(page.contains("getElementById(\"tooltip\")"));
    }
}
