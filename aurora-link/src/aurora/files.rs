//! `files` (command 4): the directories the board exposes on its SD card,
//! and the files in them.
//!
//! The command only lists. The files themselves are downloaded through
//! MCUmgr's file group, see [`crate::card`].
//!
//! Without `dir`, the board answers with the directories it exposes: those
//! of the flight logs and of the logger's files. It doesn't say which is
//! which, see [`crate::card::FileKind`]. With
//! `dir`, it lists the files directly in it, as many as fit into one
//! response. If more follow, `next` is the `start` to ask for next.

use mcumgr_toolkit::commands::McuMgrCommand;
use serde::{Deserialize, Serialize};

use super::id;

read_command!(
    /// `files` without `dir` (ro): the exposed directories
    FileDirsCmd,
    id::FILES,
    FileDirs
);

/// Response of `files` without `dir`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDirs {
    /// Absolute paths, e.g. `/MMC:/DATA`
    pub dirs: Vec<String>,
}

/// Request of `files` with `dir`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileListRequest {
    /// One of the directories from [`FileDirs`]
    pub dir: String,
    /// Index of the first file to list: 0, or `next` of the page before
    pub start: u32,
}

/// Response of `files` with `dir`: one page of the listing
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileListPage {
    /// The files on this page
    pub files: Vec<FileEntry>,
    /// Where the next page starts. `None` on the last page
    #[serde(default)]
    pub next: Option<u32>,
}

/// A file as the listing names it
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// File name, without the directory
    pub name: String,
    /// Size in bytes when it was listed
    pub size: u64,
}

/// `files` with `dir` (ro): one page of the files in a directory
#[derive(Debug, Clone)]
pub struct FileListCmd {
    /// SMP group the aurora commands are registered under
    pub group: u16,
    /// Which directory, from which file on
    pub request: FileListRequest,
}

impl FileListCmd {
    /// The page of `dir` that starts at file `start`, in the given group
    /// (normally [`GROUP_ID`](crate::aurora::GROUP_ID))
    pub fn new(group: u16, dir: &str, start: u32) -> Self {
        Self {
            group,
            request: FileListRequest {
                dir: dir.to_owned(),
                start,
            },
        }
    }
}

impl McuMgrCommand for FileListCmd {
    type Payload = FileListRequest;
    type Response = FileListPage;
    fn is_write_operation(&self) -> bool {
        false
    }
    fn group_id(&self) -> u16 {
        self.group
    }
    fn command_id(&self) -> u8 {
        id::FILES
    }
    fn data(&self) -> &FileListRequest {
        &self.request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aurora::test_util::{encode, roundtrip};
    use ciborium::cbor;

    #[test]
    fn decodes_the_directories() {
        let raw = cbor!({ "dirs" => ["/MMC:/DATA", "/MMC:/LOGS"] }).unwrap();
        let dirs: FileDirs = roundtrip(&raw);
        assert_eq!(dirs.dirs, ["/MMC:/DATA", "/MMC:/LOGS"]);
    }

    #[test]
    fn decodes_a_page_with_more_to_follow() {
        let raw = cbor!({
            "files" => [
                { "name" => "LOG.0000", "size" => 1610 },
                { "name" => "LOG.0001", "size" => 1093 },
            ],
            "next" => 2
        })
        .unwrap();
        let page: FileListPage = roundtrip(&raw);
        assert_eq!(page.files.len(), 2);
        assert_eq!(page.files[1].name, "LOG.0001");
        assert_eq!(page.files[1].size, 1093);
        assert_eq!(page.next, Some(2));
    }

    #[test]
    fn last_page_has_no_next() {
        let raw = cbor!({ "files" => [] }).unwrap();
        let page: FileListPage = roundtrip(&raw);
        assert!(page.files.is_empty());
        assert_eq!(page.next, None);
    }

    #[test]
    fn request_names_the_directory_and_the_start() {
        let request = FileListCmd::new(64, "/MMC:/LOGS", 3).request;
        let expected = cbor!({ "dir" => "/MMC:/LOGS", "start" => 3 }).unwrap();
        assert_eq!(encode(&request), encode(&expected));
    }
}
