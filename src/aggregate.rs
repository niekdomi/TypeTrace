//! In-memory rollup of chords into time buckets before they hit the database.

use std::collections::HashMap;
use std::time::SystemTime;

use crate::model::Chord;

/// One aggregated row ready to be written to storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollupRow {
    pub bucket: i64,
    pub chord: Chord,
    pub app: Option<String>,
    pub count: u32,
}

/// Counts chords per (bucket, chord, app) until they are drained.
pub struct Aggregator {
    bucket_secs: i64,
    counts: HashMap<(i64, Chord, Option<String>), u32>,
}

impl Aggregator {
    /// Creates an aggregator that rounds timestamps down to `bucket_secs`.
    pub fn new(bucket_secs: i64) -> Self {
        Self {
            bucket_secs: bucket_secs.max(1),
            counts: HashMap::new(),
        }
    }

    /// Adds one occurrence of `chord` observed at `at`.
    pub fn record(&mut self, chord: Chord, app: Option<String>, at: SystemTime) {
        let bucket = self.bucket_for(at);
        *self.counts.entry((bucket, chord, app)).or_insert(0) += 1;
    }

    /// Removes and returns every buffered row.
    pub fn drain(&mut self) -> Vec<RollupRow> {
        self.counts
            .drain()
            .map(|((bucket, chord, app), count)| RollupRow {
                bucket,
                chord,
                app,
                count,
            })
            .collect()
    }

    /// Rounds a timestamp down to the start of its bucket.
    fn bucket_for(&self, at: SystemTime) -> i64 {
        let secs = jiff::Timestamp::try_from(at).map_or(0, jiff::Timestamp::as_second);
        secs - secs.rem_euclid(self.bucket_secs)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;
    use crate::model::{KeyId, Modifiers};

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn copy() -> Chord {
        Chord::new(Modifiers::CTRL, KeyId(46), "c")
    }

    #[test]
    fn repeated_chords_collapse_into_one_row() {
        let mut agg = Aggregator::new(3600);
        agg.record(copy(), None, at(100));
        agg.record(copy(), None, at(200));
        let rows = agg.drain();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].count, 2);
        assert_eq!(rows[0].bucket, 0);
    }

    #[test]
    fn different_buckets_stay_separate() {
        let mut agg = Aggregator::new(3600);
        agg.record(copy(), None, at(100));
        agg.record(copy(), None, at(7300));
        assert_eq!(agg.drain().len(), 2);
    }

    #[test]
    fn different_apps_stay_separate() {
        let mut agg = Aggregator::new(3600);
        agg.record(copy(), Some("firefox".into()), at(0));
        agg.record(copy(), Some("kitty".into()), at(0));
        assert_eq!(agg.drain().len(), 2);
    }

    #[test]
    fn draining_empties_the_buffer() {
        let mut agg = Aggregator::new(3600);
        agg.record(copy(), None, at(0));
        assert_eq!(agg.drain().len(), 1);
        assert!(agg.drain().is_empty());
    }
}
