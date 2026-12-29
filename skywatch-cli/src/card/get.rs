//! `flight get` / `logs get`: download files from the card.
//!
//! Each file is saved in `--out` under its own name. An earlier download
//! that stopped halfway is continued, and a file that is already complete
//! is left alone. Every download is checked against the board's CRC32.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use aurora_link::{
    CardFile, DeviceErr, DownloadError, Downloaded, IfExists, Link, LinkError, LocalCopy,
    MGMT_ERR_EACCESSDENIED,
};

use super::Listing;
use super::progress::ProgressLine;
use crate::Global;
use crate::format;

#[derive(clap::Args)]
pub struct Args {
    /// Files to download: a name as the list shows it, or the full path on
    /// the board
    #[arg(required_unless_present = "all", conflicts_with = "all")]
    files: Vec<String>,

    /// Download every file the list shows
    #[arg(long)]
    all: bool,

    /// Directory to save the files in; created if needed
    #[arg(short, long, default_value = ".")]
    out: PathBuf,

    /// Download from the beginning, even where an earlier download could be
    /// continued
    #[arg(long)]
    restart: bool,
}

/// What happened to one file.
struct Outcome<'a> {
    file: &'a CardFile,
    local: PathBuf,
    /// What the local file held before.
    before: LocalCopy,
    downloaded: Downloaded,
    took: Duration,
}

pub fn run(link: &Link, listing: &Listing, args: &Args, global: &Global) -> Result<()> {
    let selected = select(listing, args)?;
    if selected.is_empty() {
        println!("The board has no {} yet.", listing.files.many);
        return Ok(());
    }

    let targets = local_paths(&selected, &args.out)?;
    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("creating {}", args.out.display()))?;

    let if_exists = if args.restart {
        IfExists::Replace
    } else {
        IfExists::Resume
    };
    let mut outcomes = Vec::new();
    for (file, local) in targets {
        let outcome = download_one(link, file, local, if_exists, global)?;
        report(&outcome, global);
        outcomes.push(outcome);
    }

    if outcomes.len() > 1 && !global.json {
        print_summary(&outcomes, &args.out);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Which files, and where to
// ---------------------------------------------------------------------------

/// The files the arguments name, each once, in the order given.
fn select<'a>(listing: &'a Listing, args: &Args) -> Result<Vec<&'a CardFile>> {
    if args.all {
        return Ok(listing.found.iter().collect());
    }

    let mut selected: Vec<&CardFile> = Vec::new();
    for wanted in &args.files {
        let file = listing.find(wanted)?;
        if !selected.contains(&file) {
            selected.push(file);
        }
    }
    Ok(selected)
}

/// Where each file goes: `out/NAME`. Two files of the same name would
/// overwrite each other, so that is an error.
fn local_paths<'a>(files: &[&'a CardFile], out: &Path) -> Result<Vec<(&'a CardFile, PathBuf)>> {
    let mut by_name: HashMap<String, &CardFile> = HashMap::new();
    for file in files {
        ensure_plain_name(&file.name)?;
        // The card is FAT, and so may be the local disk: compare without case
        if let Some(other) = by_name.insert(file.name.to_ascii_lowercase(), file) {
            bail!(
                "{} and {} have the same name and would overwrite each other; \
                 download them one at a time, each with its own --out directory",
                other.path(),
                file.path()
            );
        }
    }

    Ok(files.iter().map(|f| (*f, out.join(&f.name))).collect())
}

/// A name from the board must not lead out of `--out`.
fn ensure_plain_name(name: &str) -> Result<()> {
    // Rejects "", ".", ".." and anything with a directory in it
    let plain = Path::new(name).file_name().is_some_and(|n| n == name);
    if !plain {
        bail!("the board listed a file with an unusable name: {name:?}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Downloading
// ---------------------------------------------------------------------------

/// Plans and runs the download of one file, with a progress line.
fn download_one<'a>(
    link: &Link,
    file: &'a CardFile,
    local: PathBuf,
    if_exists: IfExists,
    global: &Global,
) -> Result<Outcome<'a>> {
    let mut line = ProgressLine::new(&file.name, global.json);
    if if_exists == IfExists::Resume && local.exists() {
        // The board reads that much of its file for a CRC32; this takes a
        // few seconds for a large flight log
        line.status("comparing with the local copy");
    }

    let plan = link
        .plan_download(&file.path(), &local, if_exists)
        .map_err(|e| explain_download_error(e, &local));
    line.clear();
    let plan = plan?;

    let started = Instant::now();
    line.start(plan.resume_at());
    let downloaded = link
        .download(&plan, &mut |progress| line.update(progress))
        .map_err(|e| explain_download_error(e, &plan.local));
    line.clear();

    Ok(Outcome {
        file,
        before: plan.local_copy,
        downloaded: downloaded?,
        took: started.elapsed(),
        local: plan.local,
    })
}

/// Adds what a failed download means, and what to do about it.
fn explain_download_error(e: DownloadError, local: &Path) -> anyhow::Error {
    let file = local.display();
    let hint = match &e {
        DownloadError::Link(link) if link.is_refused() => format!(
            "{file}: the board stopped giving out its card because it is no longer on the \
             ground. The part that arrived is kept: the same command continues from there \
             once the board is back in IDLE"
        ),
        DownloadError::Link(LinkError::Device(DeviceErr::Mgmt(MGMT_ERR_EACCESSDENIED))) => {
            format!(
                "{file}: the board gives out only files directly inside the directories it exposes"
            )
        }
        DownloadError::Mismatch { .. } => format!(
            "{file}: the download is damaged. Run the same command again to download it anew"
        ),
        _ => format!(
            "{file}: the download stopped. The part that arrived is kept: the same command \
             continues from there"
        ),
    };
    anyhow::Error::new(e).context(hint)
}

// ---------------------------------------------------------------------------
// Reporting
// ---------------------------------------------------------------------------

/// One line per file: what was done, and that it checked out.
fn report(outcome: &Outcome, global: &Global) {
    let Outcome {
        file,
        local,
        before,
        downloaded,
        took,
    } = outcome;

    if global.json {
        println!(
            "{}",
            serde_json::json!({
                "file": file.path(),
                "saved_as": local,
                "size": downloaded.size,
                "fetched": downloaded.fetched,
                "local_copy": local_copy_name(*before),
                "seconds": took.as_secs_f64(),
            })
        );
        return;
    }

    let fetched = format::bytes(downloaded.fetched);
    let took = format::duration(*took);
    let what = match before {
        LocalCopy::Complete => "already downloaded and unchanged".to_string(),
        LocalCopy::New => format!("downloaded {fetched} in {took}, checksum OK"),
        LocalCopy::Partial { len } => format!(
            "continued after {}: downloaded the remaining {fetched} in {took}, checksum OK",
            format::bytes(*len)
        ),
        LocalCopy::Different => format!(
            "the local copy differed from the board's: downloaded all {fetched} again in \
             {took}, checksum OK"
        ),
    };
    println!("{}: {what}", local.display());
}

/// For several files: how many were fetched, and where they are.
fn print_summary(outcomes: &[Outcome], out: &Path) {
    let up_to_date = outcomes
        .iter()
        .filter(|o| o.before == LocalCopy::Complete)
        .count();
    let downloaded = outcomes.len() - up_to_date;
    let fetched: u64 = outcomes.iter().map(|o| o.downloaded.fetched).sum();

    let mut parts = Vec::new();
    if downloaded > 0 {
        parts.push(format!(
            "{downloaded} downloaded ({})",
            format::bytes(fetched)
        ));
    }
    if up_to_date > 0 {
        parts.push(format!("{up_to_date} already up to date"));
    }
    let place = std::fs::canonicalize(out).unwrap_or_else(|_| out.to_owned());
    println!(
        "\n{} files in {}: {}.",
        outcomes.len(),
        place.display(),
        parts.join(", ")
    );
}

/// The name of a [`LocalCopy`] in the JSON output.
fn local_copy_name(copy: LocalCopy) -> &'static str {
    match copy {
        LocalCopy::New => "new",
        LocalCopy::Partial { .. } => "partial",
        LocalCopy::Complete => "complete",
        LocalCopy::Different => "different",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(dir: &str, name: &str) -> CardFile {
        CardFile {
            dir: dir.into(),
            name: name.into(),
            size: 0,
            kind: aurora_link::FileKind::Log,
        }
    }

    #[test]
    fn files_go_into_out_under_their_own_name() {
        let log = file("/MMC:/LOGS", "LOG.0000");
        let targets = local_paths(&[&log], Path::new("out")).unwrap();
        assert_eq!(targets[0].1, Path::new("out/LOG.0000"));
    }

    #[test]
    fn two_files_of_the_same_name_are_refused() {
        let a = file("/MMC:/LOGS", "LOG.0000");
        let b = file("/MMC:/OLD", "log.0000");
        assert!(local_paths(&[&a, &b], Path::new(".")).is_err());
    }

    #[test]
    fn names_that_leave_the_directory_are_refused() {
        for name in ["", ".", "..", "../x", "a/b", "/etc/passwd"] {
            assert!(ensure_plain_name(name).is_err(), "{name:?}");
        }
        assert!(ensure_plain_name("LOG.0000").is_ok());
    }
}
