//! The files on the board's SD card: listing and downloading them.
//!
//! The card holds two kinds of files ([`FileKind`]): the flight logs of the
//! data logger, and the files of the Zephyr logger. The aurora `files`
//! command lists the directories and the files in them
//! ([`Link::card_dirs`], [`Link::card_files`]). MCUmgr's file group
//! downloads them ([`Link::plan_download`], [`Link::download`]).
//!
//! The board only gives the card out while the vehicle is on the ground
//! (IDLE, or landed): in flight, the card belongs to the flight logger.
//! At other times every request is refused ([`LinkError::is_refused`]),
//! also in the middle of a download, which can then be resumed.

mod download;
mod file_group;
mod fs_err;

use serde::Serialize;

pub use download::{
    DownloadError, DownloadPlan, DownloadProgress, Downloaded, IfExists, LocalCopy,
};
pub use fs_err::{FS_GROUP, FsErr};

use crate::aurora::{FileDirsCmd, FileListCmd};
use crate::{Link, LinkError};

/// What a directory on the card holds
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    /// Flight logs of the data logger (`flight_N.bin`), and the state
    /// audit files of older firmware
    Flight,
    /// Messages of the Zephyr logger (`LOG.NNNN`)
    Log,
}

impl FileKind {
    /// What the directory `path` holds.
    ///
    /// The `files` command names the directories, but not what they are
    /// for. This goes by the name every aurora board gives the Zephyr
    /// logger's directory (`CONFIG_LOG_BACKEND_FS_DIR`: `/MMC:/LOGS`, and
    /// `/RAM:/logs` on native_sim). The other directories hold flight data:
    /// the flight logs (`/MMC:/DATA`) and the audit of older firmware
    /// (`/MMC:/STATE`).
    pub fn of_dir(path: &str) -> Self {
        let name = path.rsplit('/').next().unwrap_or(path);
        if name.eq_ignore_ascii_case("logs") {
            Self::Log
        } else {
            Self::Flight
        }
    }
}

/// A directory the board exposes on its card
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardDir {
    /// Absolute path, e.g. `/MMC:/DATA`
    pub path: String,
    /// What it holds
    pub kind: FileKind,
}

/// A file in one of the exposed directories
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardFile {
    /// The directory, e.g. `/MMC:/DATA`
    pub dir: String,
    /// The file name, e.g. `flight_0.bin`
    pub name: String,
    /// Size in bytes when it was listed
    pub size: u64,
    /// What it is, from its directory
    pub kind: FileKind,
}

impl CardFile {
    /// Full path on the board, e.g. `/MMC:/DATA/flight_0.bin`
    pub fn path(&self) -> String {
        format!("{}/{}", self.dir, self.name)
    }
}

impl Link {
    /// The directories the board exposes on its card
    pub fn card_dirs(&self) -> Result<Vec<CardDir>, LinkError> {
        let listing = self.run(&FileDirsCmd::new(self.aurora_group))?;
        let dirs = listing
            .dirs
            .into_iter()
            .map(|path| CardDir {
                kind: FileKind::of_dir(&path),
                path,
            })
            .collect();
        Ok(dirs)
    }

    /// The files directly in `dir`, which must be one of
    /// [`Link::card_dirs`]. Every other directory is refused with
    /// `EACCESSDENIED`.
    pub fn card_files(&self, dir: &CardDir) -> Result<Vec<CardFile>, LinkError> {
        let mut files = Vec::new();
        let mut start = 0;
        loop {
            let page = self.run(&FileListCmd::new(self.aurora_group, &dir.path, start))?;
            files.extend(page.files.into_iter().map(|entry| CardFile {
                dir: dir.path.clone(),
                name: entry.name,
                size: entry.size,
                kind: dir.kind,
            }));

            match page.next {
                // `next` always moves forward; anything else would loop forever
                Some(next) if next > start => start = next,
                _ => return Ok(files),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logs_directory_holds_the_logger_files() {
        assert_eq!(FileKind::of_dir("/MMC:/LOGS"), FileKind::Log);
        assert_eq!(FileKind::of_dir("/RAM:/logs"), FileKind::Log);
    }

    #[test]
    fn the_other_directories_hold_flight_data() {
        assert_eq!(FileKind::of_dir("/MMC:/DATA"), FileKind::Flight);
        assert_eq!(FileKind::of_dir("/MMC:/STATE"), FileKind::Flight);
    }

    #[test]
    fn path_joins_directory_and_name() {
        let file = CardFile {
            dir: "/MMC:/DATA".into(),
            name: "flight_0.bin".into(),
            size: 0,
            kind: FileKind::Flight,
        };
        assert_eq!(file.path(), "/MMC:/DATA/flight_0.bin");
    }
}
