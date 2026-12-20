//! Build, lint and packaging tasks for the Anyka camera workspace.
//!
//! Run through `./x`, which builds this for the host rather than for the
//! camera. Every task shells out to `cargo` in the workspace root, where
//! `.cargo/config.toml` already points the build at
//! `armv5te-unknown-linux-uclibceabi`.

mod checks;
mod flash;
mod gen_onvif;
mod itest;
mod kup;
mod tasks;

use clap::{CommandFactory, Parser, Subcommand};
use eyre::Result;

/// Build, lint and packaging tasks for the Anyka camera workspace.
///
/// Arguments after the task name are passed to it unchanged (including
/// `--help`, so `./x kup --help` shows kup's own options).
#[derive(Debug, Parser)]
#[command(name = "./x", bin_name = "./x")]
struct Cli {
    #[command(subcommand)]
    task: Option<Task>,
}

/// Arguments handed to a task as they were typed.
#[derive(Debug, clap::Args, PartialEq, Eq)]
struct Rest {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
    args: Vec<String>,
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
enum Task {
    /// [cargo args...] cross-compile the workspace (release).
    #[command(disable_help_flag = true)]
    Build(Rest),
    /// [cargo args...] type-check without linking.
    #[command(disable_help_flag = true)]
    Check(Rest),
    /// [cargo args...] lint, warnings denied.
    #[command(disable_help_flag = true)]
    Clippy(Rest),
    /// [--check] format, or verify formatting.
    #[command(disable_help_flag = true)]
    Fmt(Rest),
    /// cargo-deny: advisories, licences, bans, sources.
    #[command(disable_help_flag = true)]
    Deny(Rest),
    /// [-p crate...] run host-side unit tests.
    #[command(disable_help_flag = true)]
    Test(Rest),
    /// [--check] regenerate crates/onvif-schema/src/generated from the
    /// vendored WSDL/XSD, or verify the committed files are up to date.
    #[command(disable_help_flag = true)]
    GenOnvif(Rest),
    /// [--with-demos] build and stage dist/anyka_rust: vendor-free binaries,
    /// boards/, www/ if webui is built, boot/ (kboot + its lib/sys, outside
    /// the slots); --with-demos adds the SDK demos + SDK libs.
    #[command(disable_help_flag = true)]
    Dist(Rest),
    /// [--with-demos] dist, strip, and assemble the SD card tree in
    /// dist/sdcard.
    #[command(disable_help_flag = true)]
    Sd(Rest),
    /// build the web admin UI (webui/, npm) into webui/dist.
    #[command(disable_help_flag = true)]
    Webui(Rest),
    /// [--no-build] [--device /dev/sdXN] [--keep-mounted] [--with-demos]
    /// sd, then mount the card (label ANYKA) and write it. Writes the legacy
    /// tree and resets OTA A/B state: deletes slots/, boot/sel.*, boot/last
    /// and update/ packages (keeps update/state.json, camera.conf, etc/,
    /// logs/, backup/, metrics/, media/).
    #[command(disable_help_flag = true)]
    Flash(Rest),
    /// [--no-build] [-- pytest args] system tests: the SD card on a
    /// simulated camera (labgrid).
    #[command(disable_help_flag = true)]
    Itest(Rest),
    /// <binary> [args...] run a staged binary under qemu-arm-static.
    #[command(disable_help_flag = true)]
    Qemu(Rest),
    /// <user@host:dir> copy dist/anyka_rust over scp (legacy tree only: with
    /// A/B slots active the camera boots its slot; use an OTA upload
    /// instead).
    #[command(disable_help_flag = true)]
    Deploy(Rest),
    /// [--test-key | --key PATH] [--version V] [--channel stable|beta]
    /// [--seq N] ... signed OTA package from dist/anyka_rust into dist/kup:
    /// kamoder-<ver>-update.kup + manifest.json(.minisig); ./x kup --help.
    #[command(disable_help_flag = true)]
    Kup(Rest),
    /// load + validate boards/*.toml, fail on detection ties.
    #[command(disable_help_flag = true)]
    CheckBoards(Rest),
    /// fail on board literals (AV100, wlan0, /dev/venc...) in generic crates.
    #[command(disable_help_flag = true)]
    CheckLiterals(Rest),
    /// fmt --check, gen-onvif --check, check-boards, check-literals, clippy,
    /// deny, test, build.
    #[command(disable_help_flag = true)]
    Ci(Rest),
}

fn command() -> clap::Command {
    Cli::command().after_help(tasks::environment_help())
}

fn main() -> Result<()> {
    let cli = match command().try_get_matches() {
        Ok(matches) => {
            <Cli as clap::FromArgMatches>::from_arg_matches(&matches).map_err(|e| e.exit())
        }
        Err(e) => e.exit(),
    };
    let Ok(cli) = cli;
    let Some(task) = cli.task else {
        command().print_long_help()?;
        return Ok(());
    };
    match task {
        Task::Build(r) => tasks::build(&r.args),
        Task::Check(r) => tasks::check(&r.args),
        Task::Clippy(r) => tasks::clippy(&r.args),
        Task::Fmt(r) => tasks::fmt(&r.args),
        Task::Deny(r) => tasks::deny(&r.args),
        Task::Test(r) => tasks::test(&r.args),
        Task::GenOnvif(r) => gen_onvif::gen_onvif(&r.args),
        Task::Dist(r) => tasks::dist(&r.args),
        Task::Sd(r) => tasks::sd(&r.args),
        Task::Webui(r) => tasks::webui(&r.args),
        Task::Flash(r) => flash::flash(&r.args),
        Task::Itest(r) => itest::itest(&r.args),
        Task::Qemu(r) => tasks::qemu(&r.args),
        Task::Deploy(r) => tasks::deploy(&r.args),
        Task::Kup(r) => kup::kup(&r.args),
        Task::CheckBoards(r) => checks::check_boards(&r.args),
        Task::CheckLiterals(r) => checks::check_literals(&r.args),
        Task::Ci(r) => tasks::ci(&r.args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("x").chain(args.iter().copied()))
    }

    fn rest(args: &[&str]) -> Rest {
        Rest {
            args: args.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn args_pass_through_unchanged() {
        assert_eq!(
            parse(&["test", "-p", "board", "--", "--nocapture"])
                .unwrap()
                .task,
            Some(Task::Test(rest(&["-p", "board", "--", "--nocapture"])))
        );
        assert_eq!(
            parse(&["itest", "--no-build", "--", "-k", "wifi"])
                .unwrap()
                .task,
            Some(Task::Itest(rest(&["--no-build", "--", "-k", "wifi"])))
        );
        assert_eq!(
            parse(&["kup", "--help"]).unwrap().task,
            Some(Task::Kup(rest(&["--help"])))
        );
        assert_eq!(
            parse(&["check-boards"]).unwrap().task,
            Some(Task::CheckBoards(rest(&[])))
        );
        assert_eq!(
            parse(&["gen-onvif", "--check"]).unwrap().task,
            Some(Task::GenOnvif(rest(&["--check"])))
        );
    }

    #[test]
    fn no_task_and_help() {
        assert_eq!(parse(&[]).unwrap().task, None);
        assert_eq!(
            parse(&["help"]).unwrap_err().kind(),
            clap::error::ErrorKind::DisplayHelp
        );
        for flag in ["--help", "-h"] {
            assert_eq!(
                parse(&[flag]).unwrap_err().kind(),
                clap::error::ErrorKind::DisplayHelp
            );
        }
        assert_eq!(parse(&["frobnicate"]).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn cli_is_well_formed() {
        command().debug_assert();
    }
}
