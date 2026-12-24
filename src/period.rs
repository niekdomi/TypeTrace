use std::str::FromStr;

use anyhow::{Context, Error, Result};
use jiff::{Span, Zoned};

use crate::aggregate::bucket_start;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Period {
    pub label: String,
    pub start_seconds: i64,
}

impl FromStr for Period {
    type Err = Error;

    /// Parses how far back to look, counted from now.
    ///
    /// # Arguments
    /// * `text` - A duration such as `7d`, `12h` or `30m`, or `all`.
    ///
    /// # Returns
    /// The period, starting with the hourly bucket that contains its first
    /// moment.
    fn from_str(text: &str) -> Result<Self> {
        if text == "all" {
            return Ok(Self {
                label: "all time".to_string(),
                start_seconds: 0,
            });
        }
        let span = text
            .parse::<Span>()
            .context("expected `all` or a duration such as 7d, 12h or 30m")?
            .abs();
        let start = Zoned::now()
            .checked_sub(span)
            .context("duration is out of range")?;
        Ok(Self {
            label: format!("last {span:#}"),
            start_seconds: bucket_start(start.timestamp().as_second()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds_covered(text: &str) -> i64 {
        let period: Period = text.parse().unwrap();
        Zoned::now().timestamp().as_second() - period.start_seconds
    }

    #[test]
    fn periods_start_with_a_whole_bucket() {
        for (text, seconds) in [("10m", 600), ("30m", 1800), ("12h", 43_200)] {
            let covered = seconds_covered(text);
            assert!((seconds..=seconds + 3602).contains(&covered), "{text}");
            assert_eq!(text.parse::<Period>().unwrap().start_seconds % 3600, 0);
        }
    }

    #[test]
    fn the_label_repeats_the_duration() {
        assert_eq!("7d".parse::<Period>().unwrap().label, "last 7d");
        assert_eq!("7d ago".parse::<Period>().unwrap().label, "last 7d");
    }

    #[test]
    fn all_covers_everything() {
        assert_eq!("all".parse::<Period>().unwrap().start_seconds, 0);
    }

    #[test]
    fn invalid_durations_are_rejected() {
        assert!("last tuesday".parse::<Period>().is_err());
    }
}
