//! On-device check of the PTZ backend: opens it the way `anyka-onvif` will
//! and runs a few commands, printing the position after each.
//!
//! ```text
//! ptz-probe [--ptz auto|sdk|preset-motor|sim] [--presets <file>] status
//! ptz-probe goto <pan_deg> <tilt_deg>
//! ptz-probe move <pan> <tilt> <seconds>     # normalised speeds in [-1, 1]
//! ptz-probe home                            # re-home against the end stops
//! ```
//!
//! `--presets` also places the AV100 last-position file next to it; without
//! it the preset_motor backend has no saved position and homes on every run
//! unless the already-loaded driver knows where it is.
//!
//! Options go before or after the command (clap, `--help` lists them).
//!
//! Also the build gate proving the crate links against `libplat_drv`.

use anyka_ptz::{open_auto, BackendKind, OpenOptions, PtzBackend};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// On-device check of the PTZ backend.
#[derive(Debug, Parser)]
#[command(name = "ptz-probe", version)]
struct Cli {
    /// PTZ backend: auto|sdk|preset-motor|sim|none.
    #[arg(long, global = true, default_value = "auto")]
    ptz: BackendKind,
    /// Preset file; the AV100 last-position file is placed next to it.
    #[arg(long, global = true)]
    presets: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand, PartialEq)]
enum Command {
    /// Print the backend, its limits and the position.
    Status,
    /// Move to an absolute position, degrees.
    Goto {
        #[arg(allow_negative_numbers = true)]
        pan_deg: f32,
        #[arg(allow_negative_numbers = true)]
        tilt_deg: f32,
    },
    /// Move at normalised speeds in [-1, 1] for `seconds`, then stop.
    Move {
        #[arg(allow_negative_numbers = true)]
        pan: f32,
        #[arg(allow_negative_numbers = true)]
        tilt: f32,
        #[arg(value_parser = non_negative)]
        seconds: f32,
    },
    /// Re-home against the end stops.
    Home,
}

fn non_negative(s: &str) -> Result<f32, String> {
    match s.parse::<f32>() {
        Ok(v) if v >= 0.0 && v.is_finite() => Ok(v),
        Ok(_) => Err("must be a finite number >= 0".into()),
        Err(e) => Err(e.to_string()),
    }
}

fn print(ptz: &dyn PtzBackend) {
    let p = ptz.position();
    println!(
        "pan {:7.1}°  tilt {:6.1}°  {}",
        p.pan_deg,
        p.tilt_deg,
        if p.moving { "moving" } else { "idle" }
    );
}

/// Prints the position every 250 ms until idle or `timeout`.
fn watch(ptz: &dyn PtzBackend, timeout: Duration) {
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(250));
        print(ptz);
        if !ptz.position().moving || start.elapsed() > timeout {
            break;
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let options = OpenOptions {
        presets_path: cli.presets,
        ..OpenOptions::default()
    };

    let ptz = match open_auto(cli.ptz, &options) {
        Ok(Some(ptz)) => ptz,
        Ok(None) => {
            eprintln!("no PTZ hardware found");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("cannot open PTZ: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("backend: {}, limits: {:?}", ptz.name(), ptz.limits());
    print(ptz.as_ref());

    let result = match cli.command {
        Command::Status => Ok(()),
        Command::Goto { pan_deg, tilt_deg } => ptz
            .goto(pan_deg, tilt_deg)
            .map(|()| watch(ptz.as_ref(), Duration::from_secs(60))),
        Command::Move { pan, tilt, seconds } => ptz
            .continuous_move(pan, tilt)
            .and_then(|()| {
                std::thread::sleep(Duration::from_secs_f32(seconds));
                ptz.stop()
            })
            .map(|()| watch(ptz.as_ref(), Duration::from_secs(10))),
        Command::Home => ptz
            .home()
            .map(|()| watch(ptz.as_ref(), Duration::from_secs(30))),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("ptz-probe").chain(args.iter().copied()))
    }

    #[test]
    fn defaults() {
        let cli = parse(&["status"]).unwrap();
        assert_eq!(cli.ptz, BackendKind::Auto);
        assert_eq!(cli.presets, None);
        assert_eq!(cli.command, Command::Status);
    }

    #[test]
    fn goto_takes_degrees() {
        let cli = parse(&["goto", "87.5", "35"]).unwrap();
        assert_eq!(
            cli.command,
            Command::Goto {
                pan_deg: 87.5,
                tilt_deg: 35.0
            }
        );
    }

    #[test]
    fn options_before_the_command_as_before() {
        let cli = parse(&["--ptz", "sim", "--presets", "/tmp/p.json", "status"]).unwrap();
        assert_eq!(cli.ptz, BackendKind::Sim);
        assert_eq!(cli.presets, Some(PathBuf::from("/tmp/p.json")));
        let cli = parse(&["--ptz", "preset-motor", "home"]).unwrap();
        assert_eq!(cli.ptz, BackendKind::PresetMotor);
    }

    #[test]
    fn move_accepts_negative_speeds_and_rejects_negative_time() {
        let cli = parse(&["move", "-0.5", "1", "2"]).unwrap();
        assert_eq!(
            cli.command,
            Command::Move {
                pan: -0.5,
                tilt: 1.0,
                seconds: 2.0
            }
        );
        assert!(parse(&["move", "0", "0", "-1"]).is_err());
        assert!(parse(&["goto", "1"]).is_err());
        assert!(parse(&["--ptz", "bogus", "status"]).is_err());
    }
}
