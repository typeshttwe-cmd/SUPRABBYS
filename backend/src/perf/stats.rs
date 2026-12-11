//! Frame-time statistics from measured frame intervals.
//!
//! Everything here is pure arithmetic over intervals supplied by a frame
//! source. Nothing is estimated or filled in: invalid input is an error,
//! and percentiles are reported with the sample count so readers can judge
//! their reliability.

use serde::Serialize;

/// Below this many intervals, p99 is the maximum or close to it and should
/// not be read as a tail-latency figure.
pub const MIN_INTERVALS_FOR_P99: usize = 100;

/// Frame-time summary of one capture. Times are in milliseconds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameTimeStats {
    /// Number of frame intervals (presented frames minus one per segment).
    pub intervals: usize,
    /// Sum of all intervals.
    pub total_ms: f64,
    /// `intervals / total` — the mean presented frame rate.
    pub average_fps: f64,
    pub min_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    /// Pacing against a target frame rate, when one was given.
    pub budget: Option<BudgetStats>,
}

/// Pacing against a target frame rate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BudgetStats {
    pub target_fps: f64,
    /// `1000 / target_fps`.
    pub budget_ms: f64,
    /// Intervals of at least 1.5 budgets, which round to two or more frame
    /// slots: at least one target frame was missed there.
    pub late_frames: usize,
    /// Estimated target frames missed: the sum over all intervals of
    /// `round(interval / budget) - 1`, counting only positive values.
    pub missed_frames: u64,
}

impl FrameTimeStats {
    /// Computes statistics from frame intervals in milliseconds.
    ///
    /// Errors on an empty input, on any interval that is not a positive
    /// finite number, and on an invalid target frame rate.
    pub fn from_intervals_ms(intervals: &[f64], target_fps: Option<f64>) -> Result<Self, String> {
        if intervals.is_empty() {
            return Err("no frame intervals to summarise".into());
        }
        if let Some(bad) = intervals
            .iter()
            .find(|value| !value.is_finite() || **value <= 0.0)
        {
            return Err(format!(
                "frame interval {bad} ms is not a positive finite number"
            ));
        }
        if let Some(fps) = target_fps {
            if !fps.is_finite() || fps <= 0.0 {
                return Err(format!(
                    "target frame rate {fps} is not a positive finite number"
                ));
            }
        }
        let mut sorted = intervals.to_vec();
        sorted.sort_by(f64::total_cmp);
        let total_ms: f64 = sorted.iter().sum();
        let budget = target_fps.map(|target_fps| {
            let budget_ms = 1000.0 / target_fps;
            let slots = |interval: f64| (interval / budget_ms).round() as u64;
            BudgetStats {
                target_fps,
                budget_ms,
                late_frames: sorted.iter().filter(|value| slots(**value) >= 2).count(),
                missed_frames: sorted
                    .iter()
                    .map(|value| slots(*value).saturating_sub(1))
                    .sum(),
            }
        });
        Ok(Self {
            intervals: sorted.len(),
            total_ms,
            average_fps: sorted.len() as f64 * 1000.0 / total_ms,
            min_ms: sorted[0],
            p50_ms: nearest_rank(&sorted, 50.0),
            p95_ms: nearest_rank(&sorted, 95.0),
            p99_ms: nearest_rank(&sorted, 99.0),
            max_ms: sorted[sorted.len() - 1],
            budget,
        })
    }

    /// Whether there are enough intervals for p99 to mean a 1 % tail.
    pub fn p99_is_reliable(&self) -> bool {
        self.intervals >= MIN_INTERVALS_FOR_P99
    }
}

/// Nearest-rank percentile: the smallest observed value such that at least
/// `percent` % of the data is less than or equal to it. Always returns an
/// observed value, never an interpolation. `sorted` must be ascending and
/// non-empty; `percent` must be in (0, 100].
pub fn nearest_rank(sorted: &[f64], percent: f64) -> f64 {
    let n = sorted.len();
    let rank = ((percent / 100.0) * n as f64).ceil() as usize;
    sorted[rank.clamp(1, n) - 1]
}

/// Converts strictly increasing present timestamps (nanoseconds) into frame
/// intervals in milliseconds. Errors on fewer than two timestamps or on any
/// timestamp that does not increase.
pub fn intervals_from_timestamps_ns(timestamps: &[u64]) -> Result<Vec<f64>, String> {
    if timestamps.len() < 2 {
        return Err("at least two frame timestamps are needed for an interval".into());
    }
    timestamps
        .windows(2)
        .map(|pair| {
            if pair[1] > pair[0] {
                Ok((pair[1] - pair[0]) as f64 / 1_000_000.0)
            } else {
                Err(format!(
                    "frame timestamps are not strictly increasing ({} then {})",
                    pair[0], pair[1]
                ))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn nearest_rank_matches_textbook_definition() {
        // Classic example: data 15, 20, 35, 40, 50.
        let data = [15.0, 20.0, 35.0, 40.0, 50.0];
        assert_eq!(nearest_rank(&data, 5.0), 15.0);
        assert_eq!(nearest_rank(&data, 30.0), 20.0);
        assert_eq!(nearest_rank(&data, 40.0), 20.0);
        assert_eq!(nearest_rank(&data, 50.0), 35.0);
        assert_eq!(nearest_rank(&data, 100.0), 50.0);
        assert_eq!(nearest_rank(&[7.0], 99.0), 7.0);
    }

    #[test]
    fn percentiles_on_one_to_one_hundred() {
        let intervals: Vec<f64> = (1..=100).map(f64::from).collect();
        let stats = FrameTimeStats::from_intervals_ms(&intervals, None).unwrap();
        assert_eq!(stats.intervals, 100);
        assert_eq!(stats.min_ms, 1.0);
        assert_eq!(stats.p50_ms, 50.0);
        assert_eq!(stats.p95_ms, 95.0);
        assert_eq!(stats.p99_ms, 99.0);
        assert_eq!(stats.max_ms, 100.0);
        assert!(close(stats.total_ms, 5050.0));
        assert!(close(stats.average_fps, 100.0 * 1000.0 / 5050.0));
        assert!(stats.p99_is_reliable());
        assert!(stats.budget.is_none());
    }

    #[test]
    fn input_order_does_not_matter() {
        let mut intervals: Vec<f64> = (1..=200).map(|i| f64::from(i) * 0.1).collect();
        let sorted = FrameTimeStats::from_intervals_ms(&intervals, Some(120.0)).unwrap();
        intervals.reverse();
        intervals.swap(3, 150);
        assert_eq!(
            FrameTimeStats::from_intervals_ms(&intervals, Some(120.0)).unwrap(),
            sorted
        );
    }

    #[test]
    fn steady_frames_have_flat_percentiles_and_no_misses() {
        let budget = 1000.0 / 120.0;
        let stats = FrameTimeStats::from_intervals_ms(&[budget; 240], Some(120.0)).unwrap();
        assert!(close(stats.average_fps, 120.0));
        assert!(close(stats.p50_ms, budget) && close(stats.p99_ms, budget));
        let pacing = stats.budget.unwrap();
        assert!(close(pacing.budget_ms, budget));
        assert_eq!(pacing.late_frames, 0);
        assert_eq!(pacing.missed_frames, 0);
    }

    #[test]
    fn stutters_raise_the_tail_and_count_missed_frames() {
        // 120 FPS target (8.333 ms): 196 good frames, two doubled frames
        // (one missed slot each) and two 25 ms hitches (two missed slots).
        let budget = 1000.0 / 120.0;
        let mut intervals = vec![budget; 196];
        intervals.extend([2.0 * budget, 2.0 * budget, 25.0, 25.0]);
        let stats = FrameTimeStats::from_intervals_ms(&intervals, Some(120.0)).unwrap();
        assert_eq!(stats.intervals, 200);
        assert!(close(stats.p50_ms, budget));
        assert!(close(stats.p95_ms, budget));
        // Rank ceil(0.99 * 200) = 198 is the second doubled frame.
        assert!(close(stats.p99_ms, 2.0 * budget));
        assert_eq!(stats.max_ms, 25.0);
        let pacing = stats.budget.unwrap();
        assert_eq!(pacing.late_frames, 4);
        assert_eq!(pacing.missed_frames, 1 + 1 + 2 + 2);
    }

    #[test]
    fn slightly_slow_frames_are_not_counted_as_missed() {
        // 1.4 budgets rounds to one slot; 1.5 budgets rounds to two.
        let stats = FrameTimeStats::from_intervals_ms(&[14.0, 15.0], Some(100.0)).unwrap();
        let pacing = stats.budget.unwrap();
        assert_eq!(pacing.late_frames, 1);
        assert_eq!(pacing.missed_frames, 1);
    }

    #[test]
    fn small_samples_are_flagged_unreliable_for_p99() {
        let stats = FrameTimeStats::from_intervals_ms(&[8.0, 9.0, 10.0], None).unwrap();
        assert_eq!(stats.p99_ms, 10.0);
        assert!(!stats.p99_is_reliable());
    }

    #[test]
    fn invalid_input_is_rejected_not_cleaned() {
        assert!(FrameTimeStats::from_intervals_ms(&[], None).is_err());
        assert!(FrameTimeStats::from_intervals_ms(&[8.0, 0.0], None).is_err());
        assert!(FrameTimeStats::from_intervals_ms(&[8.0, -1.0], None).is_err());
        assert!(FrameTimeStats::from_intervals_ms(&[8.0, f64::NAN], None).is_err());
        assert!(FrameTimeStats::from_intervals_ms(&[8.0, f64::INFINITY], None).is_err());
        assert!(FrameTimeStats::from_intervals_ms(&[8.0], Some(0.0)).is_err());
        assert!(FrameTimeStats::from_intervals_ms(&[8.0], Some(f64::NAN)).is_err());
    }

    #[test]
    fn timestamps_convert_to_millisecond_intervals() {
        let intervals =
            intervals_from_timestamps_ns(&[1_000_000_000, 1_008_333_333, 1_016_666_666]).unwrap();
        assert!(close(intervals[0], 8.333333));
        assert!(close(intervals[1], 8.333333));
        assert!(intervals_from_timestamps_ns(&[5]).is_err());
        assert!(intervals_from_timestamps_ns(&[5, 5]).is_err());
        assert!(intervals_from_timestamps_ns(&[6, 5]).is_err());
    }
}
