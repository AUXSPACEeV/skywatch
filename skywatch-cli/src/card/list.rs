//! `flight` / `logs` (and their `list`): the files with their sizes.
//!
//! ```text
//! Log files in /MMC:/LOGS
//! NAME      SIZE
//! LOG.0000  1.6 KiB
//! LOG.0001  1.1 KiB
//!
//! 2 log files, 2.7 KiB in total.
//! Download with `skywatch-cli logs get NAME...`, or all of them with `--all`.
//! ```

use anyhow::Result;
use aurora_link::CardFile;

use super::Listing;
use crate::Global;
use crate::format::{self, Align, Table};

pub fn run(listing: &Listing, global: &Global) -> Result<()> {
    if global.json {
        print_json(listing);
        return Ok(());
    }

    let files = listing.files;
    if listing.dirs.is_empty() {
        println!("The board has no directory for {}.", files.many);
        return Ok(());
    }

    for (i, dir) in listing.dirs.iter().enumerate() {
        if i > 0 {
            println!();
        }
        let in_dir: Vec<&CardFile> = listing.found.iter().filter(|f| f.dir == dir.path).collect();
        print_dir(&dir.path, &in_dir, files.many);
    }
    print_summary(listing);
    Ok(())
}

/// A heading and a table of one directory's files.
fn print_dir(dir: &str, files: &[&CardFile], what: &str) {
    let heading = capitalized(what);
    if files.is_empty() {
        println!("{heading} in {dir}: none yet");
        return;
    }

    println!("{heading} in {dir}");
    let mut table = Table::new(&[("NAME", Align::Left), ("SIZE", Align::Right)]);
    for file in files {
        table.row(vec![file.name.clone(), format::bytes(file.size)]);
    }
    table.print();
}

/// The totals, and how to download.
fn print_summary(listing: &Listing) {
    let files = listing.files;
    let count = listing.found.len();
    if count == 0 {
        return;
    }

    let total: u64 = listing.found.iter().map(|f| f.size).sum();
    let noun = if count == 1 { files.one } else { files.many };
    println!("\n{count} {noun}, {} in total.", format::bytes(total));
    println!(
        "Download with `skywatch-cli {} get NAME...`, or all of them with `--all`.",
        files.command
    );
}

/// The listing as `{"dirs": [...], "files": [{dir, name, path, size}]}`.
fn print_json(listing: &Listing) {
    let dirs: Vec<&str> = listing.dirs.iter().map(|d| d.path.as_str()).collect();
    let files: Vec<_> = listing
        .found
        .iter()
        .map(
            |f| serde_json::json!({"dir": f.dir, "name": f.name, "path": f.path(), "size": f.size}),
        )
        .collect();
    println!("{}", serde_json::json!({ "dirs": dirs, "files": files }));
}

/// Capitalizes the first letter: "flight logs" → "Flight logs".
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
