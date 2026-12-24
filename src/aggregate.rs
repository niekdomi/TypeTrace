use std::collections::HashMap;
use std::time::SystemTime;

use crate::model::Chord;

const BUCKET_SECONDS: i64 = 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollupRow {
    pub bucket_start: i64,
    pub chord: Chord,
    pub count: u32,
}

#[derive(Default)]
pub struct Aggregator {
    counts: HashMap<(i64, Chord), u32>,
}

impl Aggregator {
    pub fn record(&mut self, chord: Chord, pressed_at: SystemTime) {
        let pressed_at_seconds =
            jiff::Timestamp::try_from(pressed_at).map_or(0, jiff::Timestamp::as_second);
        *self
            .counts
            .entry((bucket_start(pressed_at_seconds), chord))
            .or_insert(0) += 1;
    }

    /// Empties the buffer.
    ///
    /// # Returns
    /// One row per distinct bucket and chord recorded since the last call.
    pub fn drain(&mut self) -> Vec<RollupRow> {
        self.counts
            .drain()
            .map(|((bucket_start, chord), count)| RollupRow {
                bucket_start,
                chord,
                count,
            })
            .collect()
    }
}

/// Finds the hourly bucket a moment belongs to.
///
/// # Arguments
/// * `epoch_seconds` - The moment, in seconds since the Unix epoch.
///
/// # Returns
/// The start of its bucket, in seconds since the Unix epoch.
pub const fn bucket_start(epoch_seconds: i64) -> i64 {
    epoch_seconds - epoch_seconds.rem_euclid(BUCKET_SECONDS)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;
    use crate::model::Modifiers;

    fn at(epoch_seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(epoch_seconds)
    }

    fn copy_chord() -> Chord {
        Chord::new(Modifiers::CTRL, 46, "c")
    }

    #[test]
    fn repeated_chords_collapse_into_one_row() {
        let mut aggregator = Aggregator::default();
        aggregator.record(copy_chord(), at(100));
        aggregator.record(copy_chord(), at(200));
        let rows = aggregator.drain();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].count, 2);
        assert_eq!(rows[0].bucket_start, 0);
    }

    #[test]
    fn different_buckets_stay_separate() {
        let mut aggregator = Aggregator::default();
        aggregator.record(copy_chord(), at(100));
        aggregator.record(copy_chord(), at(7300));
        assert_eq!(aggregator.drain().len(), 2);
    }

    #[test]
    fn draining_empties_the_buffer() {
        let mut aggregator = Aggregator::default();
        aggregator.record(copy_chord(), at(0));
        assert_eq!(aggregator.drain().len(), 1);
        assert_eq!(aggregator.drain().len(), 0);
    }
}
