//! Command line, parsed with clap derive (CONVENTIONS "CLI").
//!
//! `--flag value` and `--flag=value` are accepted; unknown flags are errors
//! (exit 2). The parsed form is the plain [`Command`] enum `main` runs, so
//! the rest of kboot never sees clap types.

use std::path::PathBuf;

use bootctl::Slot;
use clap::{Args, Parser, Subcommand};

/// Default `guard` poll interval, seconds (design §3).
pub const DEFAULT_POLL_SECS: u64 = 10;
/// Default `activate` tries (design §6).
pub const DEFAULT_TRIES: u8 = 3;

/// The build version `--version` prints.
pub const VERSION: &str = match option_env!("KAMODER_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Select {
        root: PathBuf,
    },
    Guard {
        root: PathBuf,
        window: u64,
        poll: u64,
        dry_run: bool,
    },
    Status {
        root: PathBuf,
        json: bool,
    },
    MarkGood {
        root: PathBuf,
        slot: Option<Slot>,
    },
    Rollback {
        root: PathBuf,
    },
    Activate {
        root: PathBuf,
        slot: Slot,
        version: String,
        tries: u8,
    },
}

/// Boot-time A/B slot selector and trial guard.
#[derive(Debug, Parser)]
#[command(name = "kboot", version = VERSION)]
struct Cli {
    #[command(subcommand)]
    command: Sub,
}

/// The card root holding `anyka_rust/` (every command needs it).
#[derive(Debug, Args)]
struct Root {
    /// Card root, e.g. `/mnt`.
    #[arg(long)]
    root: PathBuf,
}

#[derive(Debug, Subcommand)]
enum Sub {
    /// Choose the slot to boot; prints KSLOT= KSLOT_DIR= KTRIAL= KVERSION=.
    Select(Root),
    /// Reboot unless the trial commits in time.
    Guard {
        #[command(flatten)]
        root: Root,
        /// Seconds the trial has to commit.
        #[arg(long, value_parser = positive)]
        window: u64,
        /// Poll interval, seconds.
        #[arg(long, value_parser = positive, default_value_t = DEFAULT_POLL_SECS)]
        poll: u64,
        /// Log instead of rebooting.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show the record and both slots.
    Status {
        #[command(flatten)]
        root: Root,
        /// Machine-readable output.
        #[arg(long)]
        json: bool,
    },
    /// Commit a slot (default: the last booted one).
    MarkGood {
        #[command(flatten)]
        root: Root,
        /// `a` or `b`.
        #[arg(long, value_parser = parse_slot)]
        slot: Option<Slot>,
    },
    /// Boot the other committed slot next.
    Rollback(Root),
    /// Make a slot the next trial boot.
    Activate {
        #[command(flatten)]
        root: Root,
        /// `a` or `b`.
        #[arg(long, value_parser = parse_slot)]
        slot: Slot,
        /// Version installed in the slot.
        #[arg(long)]
        version: String,
        /// Trial boots before falling back.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..), default_value_t = DEFAULT_TRIES)]
        tries: u8,
    },
}

/// Parses a full command line (program name first). `Err` carries clap's
/// rendered message: `--help`/`--version` (exit 0) or a usage error (exit 2).
pub fn parse<I, T>(args: I) -> Result<Command, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let cli = Cli::try_parse_from(args)?;
    Ok(match cli.command {
        Sub::Select(Root { root }) => Command::Select { root },
        Sub::Rollback(Root { root }) => Command::Rollback { root },
        Sub::Status { root, json } => Command::Status {
            root: root.root,
            json,
        },
        Sub::MarkGood { root, slot } => Command::MarkGood {
            root: root.root,
            slot,
        },
        Sub::Guard {
            root,
            window,
            poll,
            dry_run,
        } => Command::Guard {
            root: root.root,
            window,
            poll,
            dry_run,
        },
        Sub::Activate {
            root,
            slot,
            version,
            tries,
        } => Command::Activate {
            root: root.root,
            slot,
            version,
            tries,
        },
    })
}

fn parse_slot(s: &str) -> Result<Slot, String> {
    Slot::from_name(s).ok_or_else(|| format!("must be a or b, got {s:?}"))
}

fn positive(s: &str) -> Result<u64, String> {
    s.parse()
        .ok()
        .filter(|&n| n > 0)
        .ok_or_else(|| format!("must be a positive number of seconds, got {s:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Command, clap::Error> {
        parse(std::iter::once("kboot").chain(s.split_whitespace()))
    }

    #[test]
    fn parses_commands_and_defaults() {
        assert_eq!(
            p("select --root /r").unwrap(),
            Command::Select { root: "/r".into() }
        );
        assert_eq!(
            p("guard --root=/r --window 600").unwrap(),
            Command::Guard {
                root: "/r".into(),
                window: 600,
                poll: DEFAULT_POLL_SECS,
                dry_run: false
            }
        );
        assert_eq!(
            p("guard --root /r --window 2 --poll 1 --dry-run").unwrap(),
            Command::Guard {
                root: "/r".into(),
                window: 2,
                poll: 1,
                dry_run: true
            }
        );
        assert_eq!(
            p("activate --root /r --slot b --version v2").unwrap(),
            Command::Activate {
                root: "/r".into(),
                slot: Slot::B,
                version: "v2".into(),
                tries: DEFAULT_TRIES
            }
        );
        assert_eq!(
            p("mark-good --root /r").unwrap(),
            Command::MarkGood {
                root: "/r".into(),
                slot: None
            }
        );
        assert_eq!(
            p("--version").unwrap_err().kind(),
            clap::error::ErrorKind::DisplayVersion
        );
        assert_eq!(
            p("--help").unwrap_err().kind(),
            clap::error::ErrorKind::DisplayHelp
        );
        assert_eq!(
            p("status --root /r --json").unwrap(),
            Command::Status {
                root: "/r".into(),
                json: true
            }
        );
    }

    #[test]
    fn rejects_bad_input() {
        assert!(p("").is_err());
        assert!(p("select").is_err());
        assert!(p("select --root").is_err());
        assert!(p("select --root /r --json").is_err());
        assert!(p("guard --root /r").is_err());
        assert!(p("guard --root /r --window 0").is_err());
        assert!(p("guard --root /r --window x").is_err());
        assert!(p("mark-good --root /r --slot c").is_err());
        assert!(p("activate --root /r --slot b --version v --tries 0").is_err());
        assert!(p("frobnicate --root /r").is_err());
        assert!(p("select /r").is_err());
        assert!(p("activate --root /r --slot a --version v --tries 256").is_err());
        assert!(p("guard --root /r --window 5 --dry-run=yes").is_err());
        assert_eq!(p("frobnicate").unwrap_err().exit_code(), 2);
    }

    #[test]
    fn inline_values_and_defaults() {
        assert_eq!(
            p("activate --root=/r --slot=A --version=v3 --tries=1").unwrap(),
            Command::Activate {
                root: "/r".into(),
                slot: Slot::A,
                version: "v3".into(),
                tries: 1
            }
        );
        assert_eq!(
            p("mark-good --root /r --slot b").unwrap(),
            Command::MarkGood {
                root: "/r".into(),
                slot: Some(Slot::B)
            }
        );
        assert_eq!(
            p("rollback --root /r").unwrap(),
            Command::Rollback { root: "/r".into() }
        );
        assert_eq!(DEFAULT_POLL_SECS, 10);
        assert_eq!(DEFAULT_TRIES, 3);
    }
}
