//! Command-line argument parsing for the `suprabbys` binary.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Doctor,
    Status,
    Start,
    Stop,
    Install(PathBuf),
    Logs,
    Info,
    Metrics,
    Adb(Vec<String>),
    ProfileList,
    ProfileShow(String),
    ProfileSave(String),
    ProfileApply(String),
    Validate { interactive: bool },
    BenchLayers,
    BenchCapture(BenchCapture),
}

/// Arguments of `suprabbys bench capture`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BenchCapture {
    pub layer: String,
    pub seconds: u64,
    pub target_fps: Option<u32>,
    pub package: Option<String>,
}

/// Longest frame capture accepted, in seconds.
pub const MAX_CAPTURE_SECONDS: u64 = 600;

pub const USAGE: &str = "SUPRABBYS — Linux Android gaming runtime manager

Usage:
  suprabbys doctor
  suprabbys status
  suprabbys start
  suprabbys stop
  suprabbys install <file.apk>
  suprabbys logs
  suprabbys info
  suprabbys metrics
  suprabbys adb <arguments...>
  suprabbys profile list
  suprabbys profile show <name>
  suprabbys profile save <name>
  suprabbys profile apply <name>
  suprabbys validate [--interactive]
  suprabbys bench layers
  suprabbys bench capture <layer> <seconds> [--target-fps <n>] [--package <name>]

Environment:
  SUPRABBYS_RUNTIME   Android runtime to use (implemented: waydroid; default: waydroid)";

pub fn parse_args<I, S>(args: I) -> Result<CliCommand, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let args: Vec<String> = args.into_iter().map(Into::into).collect();
    let Some(command) = args.first().map(String::as_str) else {
        return Err(USAGE.into());
    };
    match command {
        "doctor" if args.len() == 1 => Ok(CliCommand::Doctor),
        "status" if args.len() == 1 => Ok(CliCommand::Status),
        "start" if args.len() == 1 => Ok(CliCommand::Start),
        "stop" if args.len() == 1 => Ok(CliCommand::Stop),
        "logs" if args.len() == 1 => Ok(CliCommand::Logs),
        "info" if args.len() == 1 => Ok(CliCommand::Info),
        "metrics" if args.len() == 1 => Ok(CliCommand::Metrics),
        "install" if args.len() == 2 => Ok(CliCommand::Install(PathBuf::from(&args[1]))),
        "adb" if args.len() > 1 => Ok(CliCommand::Adb(args[1..].to_vec())),
        "profile" => match args.get(1).map(String::as_str) {
            Some("list") if args.len() == 2 => Ok(CliCommand::ProfileList),
            Some("show") if args.len() == 3 => Ok(CliCommand::ProfileShow(args[2].clone())),
            Some("save") if args.len() == 3 => Ok(CliCommand::ProfileSave(args[2].clone())),
            Some("apply") if args.len() == 3 => Ok(CliCommand::ProfileApply(args[2].clone())),
            _ => Err(USAGE.into()),
        },
        "validate" if args.len() == 1 => Ok(CliCommand::Validate { interactive: false }),
        "validate" if args.len() == 2 && args[1] == "--interactive" => {
            Ok(CliCommand::Validate { interactive: true })
        }
        "bench" => match args.get(1).map(String::as_str) {
            Some("layers") if args.len() == 2 => Ok(CliCommand::BenchLayers),
            Some("capture") => parse_bench_capture(&args[2..]).map(CliCommand::BenchCapture),
            _ => Err(USAGE.into()),
        },
        _ => Err(USAGE.into()),
    }
}

fn parse_bench_capture(args: &[String]) -> Result<BenchCapture, String> {
    let [layer, seconds, options @ ..] = args else {
        return Err(USAGE.into());
    };
    let seconds: u64 = seconds
        .parse()
        .ok()
        .filter(|seconds| (1..=MAX_CAPTURE_SECONDS).contains(seconds))
        .ok_or_else(|| {
            format!("<seconds> must be a whole number from 1 to {MAX_CAPTURE_SECONDS}")
        })?;
    let mut capture = BenchCapture {
        layer: layer.clone(),
        seconds,
        target_fps: None,
        package: None,
    };
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let value = options
            .next()
            .ok_or_else(|| format!("{option} needs a value\n\n{USAGE}"))?;
        match option.as_str() {
            "--target-fps" if capture.target_fps.is_none() => {
                capture.target_fps = Some(
                    value
                        .parse()
                        .ok()
                        .filter(|fps| (1..=1000).contains(fps))
                        .ok_or_else(|| {
                            "--target-fps must be a whole number from 1 to 1000".to_owned()
                        })?,
                )
            }
            "--package" if capture.package.is_none() => capture.package = Some(value.clone()),
            _ => return Err(USAGE.into()),
        }
    }
    if capture.layer.trim().is_empty() {
        return Err("<layer> must not be empty".into());
    }
    Ok(capture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands_and_rejects_missing_arguments() {
        assert_eq!(parse_args(["status"]).unwrap(), CliCommand::Status);
        assert_eq!(
            parse_args(["install", "game.apk"]).unwrap(),
            CliCommand::Install(PathBuf::from("game.apk"))
        );
        assert_eq!(
            parse_args(["profile", "apply", "standoff2"]).unwrap(),
            CliCommand::ProfileApply("standoff2".into())
        );
        assert!(parse_args(["install"]).is_err());
        assert!(parse_args(["unknown"]).is_err());
    }

    #[test]
    fn parses_validate_and_bench_commands() {
        assert_eq!(
            parse_args(["validate"]).unwrap(),
            CliCommand::Validate { interactive: false }
        );
        assert_eq!(
            parse_args(["validate", "--interactive"]).unwrap(),
            CliCommand::Validate { interactive: true }
        );
        assert!(parse_args(["validate", "--force"]).is_err());
        assert_eq!(
            parse_args(["bench", "layers"]).unwrap(),
            CliCommand::BenchLayers
        );
        assert_eq!(
            parse_args([
                "bench",
                "capture",
                "SurfaceView[x](BLAST)#4",
                "30",
                "--target-fps",
                "120",
                "--package",
                "com.example.game"
            ])
            .unwrap(),
            CliCommand::BenchCapture(BenchCapture {
                layer: "SurfaceView[x](BLAST)#4".into(),
                seconds: 30,
                target_fps: Some(120),
                package: Some("com.example.game".into()),
            })
        );
        assert!(parse_args(["bench", "capture", "layer"]).is_err());
        assert!(parse_args(["bench", "capture", "layer", "0"]).is_err());
        assert!(parse_args(["bench", "capture", "layer", "601"]).is_err());
        assert!(parse_args(["bench", "capture", "layer", "5", "--target-fps"]).is_err());
        assert!(parse_args(["bench", "capture", "layer", "5", "--target-fps", "0"]).is_err());
        assert!(parse_args(["bench", "capture", "layer", "5", "--bogus", "1"]).is_err());
        assert!(parse_args(["bench", "capture", " ", "5"]).is_err());
    }
}
