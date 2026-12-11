//! Frame timing: sources, statistics and the frame-timing CSV (format v2).
//!
//! A frame rate is only ever derived from timestamps a [`FrameSource`]
//! actually observed. Each capture carries its source description and its
//! verification status into every report and CSV row.

pub mod stats;
pub mod surfaceflinger;

use crate::benchmark::{csv_escape, optional};
use crate::paths::data_directory;
use serde::Serialize;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub use stats::{intervals_from_timestamps_ns, FrameTimeStats, MIN_INTERVALS_FOR_P99};

/// Whether a frame source has been validated on the runtime it reads from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SourceVerification {
    /// Not validated; the reason says what is missing.
    Unverified(String),
    /// Validated; the evidence names host, runtime and method.
    Verified(String),
}

impl SourceVerification {
    pub fn is_verified(&self) -> bool {
        matches!(self, Self::Verified(_))
    }

    pub fn note(&self) -> &str {
        match self {
            Self::Unverified(note) | Self::Verified(note) => note,
        }
    }
}

/// A source of presented-frame timestamps.
pub trait FrameSource {
    /// What is measured and how, for reports.
    fn describe(&self) -> String;
    fn verification(&self) -> SourceVerification;
    /// Records frames for `duration`. Blocks.
    fn capture(&mut self, duration: Duration) -> Result<FrameCapture, String>;
}

/// Presented-frame timestamps from one capture.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameCapture {
    pub source: String,
    pub verification: SourceVerification,
    /// Display refresh period reported by the source, if any.
    pub refresh_period_ns: Option<u64>,
    /// Contiguous runs of present timestamps (ns, ascending). Intervals are
    /// computed within a segment, never across segments.
    pub segments: Vec<Vec<u64>>,
    /// Places where frames were lost between segments.
    pub gaps: usize,
    /// Number of reads from the source.
    pub polls: usize,
}

impl FrameCapture {
    /// Frame intervals (ms) of all segments, never spanning a gap.
    pub fn intervals_ms(&self) -> Result<Vec<f64>, String> {
        let mut intervals = Vec::new();
        for segment in &self.segments {
            intervals.extend(intervals_from_timestamps_ns(segment)?);
        }
        if intervals.is_empty() {
            Err("no new frames were presented on this layer during the capture".into())
        } else {
            Ok(intervals)
        }
    }
}

/// Context recorded with each capture so results are reproducible.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CaptureContext {
    pub runtime: String,
    pub layer: String,
    pub requested_seconds: u64,
    pub game_package: Option<String>,
    pub game_version: Option<String>,
    pub android_fingerprint: Option<String>,
    pub host_gpu: Option<String>,
    pub host_driver: Option<String>,
}

pub const FRAMES_CSV_HEADER: &str = "format,unix_seconds,runtime,source,source_verified,source_note,layer,game_package,game_version,android_fingerprint,host_gpu,host_driver,requested_seconds,polls,gaps,refresh_period_ns,intervals,average_fps,min_ms,p50_ms,p95_ms,p99_ms,max_ms,p99_reliable,target_fps,late_frames,missed_frames";

/// One CSV v2 row. Unknown values are empty, never zero.
pub fn frames_csv_row(
    unix_seconds: u64,
    context: &CaptureContext,
    capture: &FrameCapture,
    stats: &FrameTimeStats,
) -> String {
    let text = |value: Option<&str>| csv_escape(value.unwrap_or(""));
    let budget = stats.budget.as_ref();
    [
        "v2".to_owned(),
        unix_seconds.to_string(),
        csv_escape(&context.runtime),
        csv_escape(&capture.source),
        capture.verification.is_verified().to_string(),
        csv_escape(capture.verification.note()),
        csv_escape(&context.layer),
        text(context.game_package.as_deref()),
        text(context.game_version.as_deref()),
        text(context.android_fingerprint.as_deref()),
        text(context.host_gpu.as_deref()),
        text(context.host_driver.as_deref()),
        context.requested_seconds.to_string(),
        capture.polls.to_string(),
        capture.gaps.to_string(),
        optional(&capture.refresh_period_ns),
        stats.intervals.to_string(),
        format!("{:.3}", stats.average_fps),
        format!("{:.3}", stats.min_ms),
        format!("{:.3}", stats.p50_ms),
        format!("{:.3}", stats.p95_ms),
        format!("{:.3}", stats.p99_ms),
        format!("{:.3}", stats.max_ms),
        stats.p99_is_reliable().to_string(),
        optional(&budget.map(|b| b.target_fps)),
        optional(&budget.map(|b| b.late_frames)),
        optional(&budget.map(|b| b.missed_frames)),
    ]
    .join(",")
}

/// Appends a row to `$XDG_DATA_HOME/suprabbys/benchmarks/frames.csv`.
pub fn append_frames_csv(
    context: &CaptureContext,
    capture: &FrameCapture,
    stats: &FrameTimeStats,
) -> Result<PathBuf, String> {
    let directory = data_directory()?.join("suprabbys").join("benchmarks");
    fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create benchmark directory: {error}"))?;
    let path = directory.join("frames.csv");
    let new_file = !path.exists();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("Could not open frame-timing log: {error}"))?;
    if new_file {
        writeln!(file, "{FRAMES_CSV_HEADER}").map_err(|error| error.to_string())?;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    writeln!(file, "{}", frames_csv_row(now, context, capture, stats))
        .map_err(|error| format!("Could not append frame-timing row: {error}"))?;
    Ok(path)
}

/// Android package names: letters, digits, `_` and `.`, as Android allows.
pub fn valid_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.contains('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// The first `versionName=` in `dumpsys package <name>` output.
pub fn parse_version_name(dumpsys_package: &str) -> Option<String> {
    dumpsys_package.lines().find_map(|line| {
        line.trim()
            .strip_prefix("versionName=")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_capture() -> FrameCapture {
        FrameCapture {
            source: "SurfaceFlinger, test".into(),
            verification: SourceVerification::Unverified("not validated, yet".into()),
            refresh_period_ns: Some(8_333_333),
            segments: vec![
                vec![0, 8_000_000, 16_000_000],
                vec![100_000_000, 110_000_000],
            ],
            gaps: 1,
            polls: 4,
        }
    }

    #[test]
    fn capture_intervals_never_span_segments() {
        let intervals = sample_capture().intervals_ms().unwrap();
        assert_eq!(intervals, vec![8.0, 8.0, 10.0]);
    }

    #[test]
    fn csv_row_matches_header_and_keeps_unknowns_empty() {
        let capture = sample_capture();
        let stats =
            FrameTimeStats::from_intervals_ms(&capture.intervals_ms().unwrap(), None).unwrap();
        let context = CaptureContext {
            runtime: "waydroid".into(),
            layer: "SurfaceView[x](BLAST)#3".into(),
            requested_seconds: 10,
            ..CaptureContext::default()
        };
        let row = frames_csv_row(1_700_000_000, &context, &capture, &stats);
        // Quoted fields contain commas; count columns on a simple split of
        // the header and on a parsed row.
        let columns = FRAMES_CSV_HEADER.split(',').count();
        let parsed = parse_csv_line(&row);
        assert_eq!(parsed.len(), columns, "{row}");
        let field = |name: &str| {
            let index = FRAMES_CSV_HEADER
                .split(',')
                .position(|h| h == name)
                .unwrap();
            parsed[index].clone()
        };
        assert_eq!(field("format"), "v2");
        assert_eq!(field("source_verified"), "false");
        assert_eq!(field("source_note"), "not validated, yet");
        assert_eq!(field("game_version"), "");
        assert_eq!(field("host_gpu"), "");
        assert_eq!(field("target_fps"), "");
        assert_eq!(field("gaps"), "1");
        assert_eq!(field("intervals"), "3");
        assert_eq!(field("p99_reliable"), "false");
    }

    /// Minimal CSV field splitter for the test (handles quotes).
    fn parse_csv_line(line: &str) -> Vec<String> {
        let mut fields = vec![String::new()];
        let mut quoted = false;
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match (c, quoted) {
                ('"', true) if chars.peek() == Some(&'"') => {
                    chars.next();
                    fields.last_mut().unwrap().push('"');
                }
                ('"', _) => quoted = !quoted,
                (',', false) => fields.push(String::new()),
                (c, _) => fields.last_mut().unwrap().push(c),
            }
        }
        fields
    }

    #[test]
    fn package_names_and_versions() {
        assert!(valid_package_name("com.axlebolt.standoff2"));
        assert!(!valid_package_name("standoff2"));
        assert!(!valid_package_name("com.x; reboot"));
        assert!(!valid_package_name(""));
        let dumpsys = "Packages:\n  Package [com.example.game] (1a2b):\n    versionCode=123 minSdk=24\n    versionName=0.38.1\n";
        assert_eq!(parse_version_name(dumpsys).as_deref(), Some("0.38.1"));
        assert_eq!(parse_version_name("Unable to find package\n"), None);
    }
}
