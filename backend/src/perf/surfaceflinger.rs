//! Frame source: SurfaceFlinger per-layer present timestamps over ADB.
//!
//! `dumpsys SurfaceFlinger --latency <layer>` prints the display refresh
//! period (ns) on its first line, then one line per recent frame with three
//! timestamps (ns): desired present, **actual present**, frame ready.
//! Slots without a frame are `0`, and a frame whose fence has not signalled
//! yet reads `INT64_MAX`. AOSP keeps the last 128 frames per layer, so a
//! capture longer than that is stitched together from repeated polls.
//!
//! **Verification status:** this parser and the stitching logic are
//! unit-tested against inputs written from the AOSP format above, not
//! against output captured from Waydroid. Whether Waydroid's composer
//! reports real present fences here is untested until hardware gate G0.

use super::{FrameCapture, FrameSource, SourceVerification};
use crate::adb::adb;
use std::{thread, time::Duration, time::Instant};

/// Frames AOSP's FrameTracker keeps per layer.
pub const LATENCY_HISTORY_FRAMES: usize = 128;
/// Poll interval. 128 frames last ~427 ms at 300 FPS, so 250 ms leaves
/// margin for ADB round-trips; gaps are still detected if it is exceeded.
pub const POLL_INTERVAL: Duration = Duration::from_millis(250);

const PENDING: u64 = i64::MAX as u64;

/// One parsed `--latency` dump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatencyDump {
    pub refresh_period_ns: u64,
    /// Actual present times, ascending, without empty or pending slots.
    pub present_times_ns: Vec<u64>,
}

/// Parses `dumpsys SurfaceFlinger --latency <layer>` output. Malformed
/// lines are an error rather than skipped, so bad data is never averaged in.
pub fn parse_latency(text: &str) -> Result<LatencyDump, String> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines
        .next()
        .ok_or_else(|| "empty SurfaceFlinger latency output".to_owned())?;
    let refresh_period_ns: u64 = first.parse().map_err(|_| {
        format!("SurfaceFlinger latency output did not start with a refresh period: {first}")
    })?;
    let mut present_times_ns = Vec::new();
    for line in lines {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [_, present, _] = fields.as_slice() else {
            return Err(format!("unexpected SurfaceFlinger latency line: {line}"));
        };
        let present: u64 = present
            .parse()
            .map_err(|_| format!("unexpected SurfaceFlinger latency line: {line}"))?;
        if present != 0 && present != PENDING {
            present_times_ns.push(present);
        }
    }
    present_times_ns.sort_unstable();
    present_times_ns.dedup();
    Ok(LatencyDump {
        refresh_period_ns,
        present_times_ns,
    })
}

/// Parses `dumpsys SurfaceFlinger --list` (one layer name per line).
pub fn parse_layer_list(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Quotes one word for the Android device shell. `adb shell` joins its
/// arguments into a single command string, and layer names contain
/// `[`, `(`, `#` and spaces.
pub fn device_shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Accumulates frames from successive dumps into contiguous segments.
///
/// The first dump is a baseline: its frames predate the capture window and
/// are not counted. A later dump continues the current segment when it
/// overlaps it (contains the last known timestamp or older). Otherwise more
/// than 128 frames passed between polls, frames were lost, and a new
/// segment starts, so no interval ever spans the gap.
#[derive(Debug, Default)]
pub struct FrameStitcher {
    baseline_end: Option<u64>,
    segments: Vec<Vec<u64>>,
    refresh_period_ns: Option<u64>,
    polls: usize,
}

impl FrameStitcher {
    pub fn add(&mut self, dump: &LatencyDump) {
        self.polls += 1;
        if dump.refresh_period_ns > 0 {
            self.refresh_period_ns = Some(dump.refresh_period_ns);
        }
        let Some(&newest) = dump.present_times_ns.last() else {
            return;
        };
        let Some(baseline_end) = self.baseline_end else {
            self.baseline_end = Some(newest);
            return;
        };
        let last_known = self
            .segments
            .last()
            .and_then(|segment| segment.last().copied())
            .unwrap_or(baseline_end);
        let oldest = dump.present_times_ns[0];
        let fresh = dump
            .present_times_ns
            .iter()
            .copied()
            .filter(|t| *t > last_known);
        if oldest <= last_known {
            // Overlap: continue the current segment (or start the first one
            // right after the baseline, which is also contiguous).
            match self.segments.last_mut() {
                Some(segment) => segment.extend(fresh),
                None => self
                    .segments
                    .push(std::iter::once(last_known).chain(fresh).collect()),
            }
        } else {
            self.segments.push(fresh.collect());
        }
    }

    pub fn finish(self, source: String, verification: SourceVerification) -> FrameCapture {
        let gaps = self.segments.len().saturating_sub(1);
        FrameCapture {
            source,
            verification,
            refresh_period_ns: self.refresh_period_ns,
            segments: self
                .segments
                .into_iter()
                .filter(|segment| segment.len() >= 2)
                .collect(),
            gaps,
            polls: self.polls,
        }
    }
}

/// SurfaceFlinger `--latency` frame source for one layer, read over ADB.
pub struct SurfaceFlingerSource {
    layer: String,
}

impl SurfaceFlingerSource {
    pub fn new(layer: impl Into<String>) -> Self {
        Self {
            layer: layer.into(),
        }
    }

    fn dump(&self) -> Result<LatencyDump, String> {
        let command = format!(
            "dumpsys SurfaceFlinger --latency {}",
            device_shell_quote(&self.layer)
        );
        let output = adb(&["shell", &command])?;
        parse_latency(&String::from_utf8_lossy(&output.stdout))
    }
}

/// Lists SurfaceFlinger layers on the connected Android device.
pub fn list_layers() -> Result<Vec<String>, String> {
    let output = adb(&["shell", "dumpsys SurfaceFlinger --list"])?;
    Ok(parse_layer_list(&String::from_utf8_lossy(&output.stdout)))
}

impl FrameSource for SurfaceFlingerSource {
    fn describe(&self) -> String {
        format!(
            "SurfaceFlinger --latency present timestamps via ADB (layer: {})",
            self.layer
        )
    }

    fn verification(&self) -> SourceVerification {
        SourceVerification::Unverified(
            "SurfaceFlinger present timestamps have not yet been validated on this runtime \
             (hardware gate G0)"
                .into(),
        )
    }

    fn capture(&mut self, duration: Duration) -> Result<FrameCapture, String> {
        let mut stitcher = FrameStitcher::default();
        stitcher.add(&self.dump()?);
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            thread::sleep(POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now())));
            stitcher.add(&self.dump()?);
        }
        Ok(stitcher.finish(self.describe(), self.verification()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dump in the AOSP `--latency` format with 120 Hz refresh and frames
    /// presented every 8.333 ms from `start`, padded with empty slots and
    /// one pending frame like a live buffer.
    fn dump_text(start: u64, frames: u64) -> String {
        let mut text = String::from("8333333\n0\t0\t0\n0\t0\t0\n");
        for i in 0..frames {
            let present = start + i * 8_333_333;
            text.push_str(&format!(
                "{}\t{present}\t{}\n",
                present - 4_000_000,
                present - 2_000_000
            ));
        }
        text.push_str(&format!("{0}\t{0}\t{0}\n", i64::MAX));
        text
    }

    #[test]
    fn parses_refresh_period_and_present_column_only() {
        let dump = parse_latency(&dump_text(1_000_000_000, 3)).unwrap();
        assert_eq!(dump.refresh_period_ns, 8_333_333);
        assert_eq!(
            dump.present_times_ns,
            vec![1_000_000_000, 1_008_333_333, 1_016_666_666]
        );
    }

    #[test]
    fn unknown_layer_output_has_no_frames() {
        // An unknown layer prints only the refresh period.
        let dump = parse_latency("16666666\n").unwrap();
        assert!(dump.present_times_ns.is_empty());
    }

    #[test]
    fn malformed_output_is_an_error() {
        assert!(parse_latency("").is_err());
        assert!(parse_latency("Permission Denial: can't dump SurfaceFlinger\n").is_err());
        assert!(parse_latency("16666666\n1\t2\n").is_err());
        assert!(parse_latency("16666666\n1\tx\t3\n").is_err());
    }

    #[test]
    fn layer_names_are_quoted_for_the_device_shell() {
        assert_eq!(
            device_shell_quote("SurfaceView[com.example/a.B](BLAST)#12"),
            "'SurfaceView[com.example/a.B](BLAST)#12'"
        );
        assert_eq!(device_shell_quote("it's"), r"'it'\''s'");
        assert_eq!(
            parse_layer_list("  a#1 \n\nb[c]#2\n"),
            vec!["a#1", "b[c]#2"]
        );
    }

    fn capture(dumps: &[String]) -> FrameCapture {
        let mut stitcher = FrameStitcher::default();
        for text in dumps {
            stitcher.add(&parse_latency(text).unwrap());
        }
        stitcher.finish("test".into(), SourceVerification::Unverified("test".into()))
    }

    #[test]
    fn baseline_frames_are_excluded_and_overlapping_polls_merge() {
        let t0 = 1_000_000_000;
        let step = 8_333_333;
        // Baseline: frames 0..100. Poll 2: frames 60..180 (overlaps).
        // Poll 3: frames 150..270 (overlaps).
        let capture = capture(&[
            dump_text(t0, 100),
            dump_text(t0 + 60 * step, 120),
            dump_text(t0 + 150 * step, 120),
        ]);
        assert_eq!(capture.polls, 3);
        assert_eq!(capture.gaps, 0);
        assert_eq!(capture.segments.len(), 1);
        // Starts at the last baseline frame (99), ends at frame 269.
        let segment = &capture.segments[0];
        assert_eq!(segment.first(), Some(&(t0 + 99 * step)));
        assert_eq!(segment.last(), Some(&(t0 + 269 * step)));
        assert_eq!(segment.len(), 171);
        assert!(segment.windows(2).all(|w| w[1] - w[0] == step));
        assert_eq!(capture.refresh_period_ns, Some(8_333_333));
    }

    #[test]
    fn lost_frames_start_a_new_segment_instead_of_a_fake_long_frame() {
        let t0 = 1_000_000_000;
        let step = 8_333_333;
        // Poll 3 starts at frame 400: frames 180..400 were never seen.
        let capture = capture(&[
            dump_text(t0, 100),
            dump_text(t0 + 60 * step, 120),
            dump_text(t0 + 400 * step, 128),
        ]);
        assert_eq!(capture.gaps, 1);
        assert_eq!(capture.segments.len(), 2);
        let intervals = capture.intervals_ms().unwrap();
        // 80 intervals in segment one, 127 in segment two, none across the gap.
        assert_eq!(intervals.len(), 80 + 127);
        assert!(intervals.iter().all(|ms| (ms - 8.333333).abs() < 1e-6));
    }

    #[test]
    fn no_new_frames_yields_no_intervals() {
        let text = dump_text(1_000_000_000, 50);
        let capture = capture(&[text.clone(), text.clone(), text]);
        assert!(capture.segments.is_empty());
        assert!(capture.intervals_ms().is_err());
    }
}
