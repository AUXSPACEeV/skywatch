//! Files on the board's SD card, shared by two commands:
//!
//! - `flight`: the flight logs of the data logger (`flight_N.bin`)
//! - `logs`: the files of the Zephyr logger (`LOG.NNNN`)
//!
//! Both list their files and download them. The board gives its card out
//! only on the ground (IDLE, or landed). A download is saved under the
//! file's own name, continues where an earlier one stopped, and is checked
//! against the board's CRC32.

mod get;
mod list;
mod progress;

use anyhow::{Context, Result, bail};
use aurora_link::{CardDir, CardFile, DeviceErr, FileKind, Link, LinkError, MGMT_ERR_ENOTSUP};
use clap::Subcommand;

use crate::Global;
use crate::connect::connect;

/// The kind of file a command handles, and how it talks about it
pub struct Files {
    /// Which files
    pub kind: FileKind,
    /// The command, for hints like "`skywatch-cli flight` lists them"
    pub command: &'static str,
    /// One file, e.g. "flight log"
    pub one: &'static str,
    /// Several files, e.g. "flight logs"
    pub many: &'static str,
}

/// `skywatch-cli flight`
pub const FLIGHT_LOGS: Files = Files {
    kind: FileKind::Flight,
    command: "flight",
    one: "flight log",
    many: "flight logs",
};

/// `skywatch-cli logs`
pub const LOG_FILES: Files = Files {
    kind: FileKind::Log,
    command: "logs",
    one: "log file",
    many: "log files",
};

impl Files {
    /// The `Files` of the other command, for "that is a log file" hints
    fn of_kind(kind: FileKind) -> &'static Files {
        match kind {
            FileKind::Flight => &FLIGHT_LOGS,
            FileKind::Log => &LOG_FILES,
        }
    }
}

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// List the files with their sizes (the default)
    List,
    /// Download files by name, or all of them with --all
    Get(get::Args),
}

pub fn run(global: &Global, args: &Args, files: &'static Files) -> Result<()> {
    let link = connect(global)?;
    ensure_on_ground(&link)?;
    let listing = Listing::read(&link, files)?;

    match &args.action {
        None | Some(Action::List) => list::run(&listing, global),
        Some(Action::Get(get)) => get::run(&link, &listing, get, global),
    }
}

/// The board refuses every SD card request unless it is on the ground.
/// Asking first gives a clearer message than the refusal
fn ensure_on_ground(link: &Link) -> Result<()> {
    let state = link.state().context("reading the flight state")?;
    if !state.writable {
        bail!(
            "the board gives out its SD card only on the ground (IDLE or landed); it is in {}",
            state.state
        );
    }
    Ok(())
}

/// The files of one kind on the board, directory by directory
pub struct Listing {
    /// What the command is about
    pub files: &'static Files,
    /// The directories with files of that kind, in the board's order
    pub dirs: Vec<CardDir>,
    /// Their files, directory by directory
    pub found: Vec<CardFile>,
    /// The files of the other kind, to point at the other command
    others: Vec<CardFile>,
}

impl Listing {
    /// Lists every exposed directory: those of `files.kind`, and the
    /// others for the hint when a name belongs to the other command
    fn read(link: &Link, files: &'static Files) -> Result<Self> {
        let all_dirs = link.card_dirs().map_err(explain_listing_error)?;

        let mut listing = Self {
            files,
            dirs: Vec::new(),
            found: Vec::new(),
            others: Vec::new(),
        };
        for dir in all_dirs {
            let in_dir = link
                .card_files(&dir)
                .map_err(explain_listing_error)
                .with_context(|| format!("listing {}", dir.path))?;
            if dir.kind == files.kind {
                listing.found.extend(in_dir);
                listing.dirs.push(dir);
            } else {
                listing.others.extend(in_dir);
            }
        }
        Ok(listing)
    }

    /// The file `wanted` names: its full path, or its name if only one
    /// directory has a file of that name. Case doesn't matter: the card is
    /// FAT formatted
    fn find(&self, wanted: &str) -> Result<&CardFile> {
        let named = |f: &&CardFile| {
            f.name.eq_ignore_ascii_case(wanted) || f.path().eq_ignore_ascii_case(wanted)
        };
        let matches: Vec<&CardFile> = self.found.iter().filter(named).collect();

        match matches.as_slice() {
            [file] => Ok(file),
            [] => bail!(self.not_found(wanted)),
            several => bail!(
                "there is a {wanted} in several directories; pick one by its full path: {}",
                several
                    .iter()
                    .map(|f| f.path())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// "No such file", pointing at the other command if it has one
    fn not_found(&self, wanted: &str) -> String {
        let elsewhere = self
            .others
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(wanted) || f.path().eq_ignore_ascii_case(wanted));
        match elsewhere {
            Some(file) => {
                let other = Files::of_kind(file.kind);
                format!(
                    "{wanted} is a {}, not a {}: `skywatch-cli {} get {wanted}`",
                    other.one, self.files.one, other.command
                )
            }
            None => format!(
                "the board has no {} called {wanted}; `skywatch-cli {}` lists them",
                self.files.one, self.files.command
            ),
        }
    }
}

/// Adds what a failed listing means
fn explain_listing_error(e: LinkError) -> anyhow::Error {
    let hint = match &e {
        LinkError::Device(DeviceErr::Mgmt(MGMT_ERR_ENOTSUP)) => {
            "this firmware can't list its SD card (built without CONFIG_AURORA_MGMT_FILES)"
        }
        _ => "listing the SD card",
    };
    anyhow::Error::new(e).context(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(dir: &str, name: &str, kind: FileKind) -> CardFile {
        CardFile {
            dir: dir.into(),
            name: name.into(),
            size: 0,
            kind,
        }
    }

    /// Log files in two directories, and a flight log
    fn log_listing() -> Listing {
        Listing {
            files: &LOG_FILES,
            dirs: Vec::new(),
            found: vec![
                file("/MMC:/LOGS", "LOG.0000", FileKind::Log),
                file("/MMC:/OLD", "LOG.0000", FileKind::Log),
                file("/MMC:/LOGS", "LOG.0001", FileKind::Log),
            ],
            others: vec![file("/MMC:/DATA", "flight_0.bin", FileKind::Flight)],
        }
    }

    #[test]
    fn finds_a_file_by_name_in_any_case() {
        let listing = log_listing();
        let found = listing.find("log.0001").unwrap();
        assert_eq!(found.path(), "/MMC:/LOGS/LOG.0001");
    }

    #[test]
    fn a_name_in_two_directories_needs_the_full_path() {
        let listing = log_listing();
        let error = listing.find("LOG.0000").unwrap_err().to_string();
        assert!(error.contains("/MMC:/LOGS/LOG.0000, /MMC:/OLD/LOG.0000"));
        assert_eq!(listing.find("/MMC:/OLD/LOG.0000").unwrap().dir, "/MMC:/OLD");
    }

    #[test]
    fn a_file_of_the_other_kind_points_at_the_other_command() {
        let error = log_listing().find("flight_0.bin").unwrap_err().to_string();
        assert!(
            error.contains("`skywatch-cli flight get flight_0.bin`"),
            "{error}"
        );
    }

    #[test]
    fn unknown_names_are_an_error() {
        let error = log_listing().find("LOG.0009").unwrap_err().to_string();
        assert!(error.contains("no log file called LOG.0009"), "{error}");
    }
}
