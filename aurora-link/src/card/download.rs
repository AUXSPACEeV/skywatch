//! Downloading a file from the card: resumable, and checked against the board's
//! CRC32.
//!
//! A download has two steps:
//! 1. [`Link::plan_download`] looks at the local file. If it holds the start
//!    of the file on the board (the same CRC32 as the same bytes there), the
//!    download continues after it. Otherwise it starts from the beginning.
//! 2. [`Link::download`] fetches the rest chunk by chunk, then compares the
//!    CRC32 of the whole local file with the board's.
//!
//! The local file is written as the chunks come in, so an interrupted
//! download leaves the part that arrived, ready to be resumed.
//!
//! A file that grows while it is downloaded, like the text log the board is
//! writing, is fetched up to the size it had when the download was planned.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use crate::{Link, LinkError};

/// What to do with a local file that is already there
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfExists {
    /// Continue after it if it is the start of the file on the board
    Resume,
    /// Download the whole file again and overwrite it
    Replace,
}

/// What the local file holds, compared with the file on the board
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalCopy {
    /// Nothing to continue from: there is no local file, or it is replaced
    New,
    /// The first `len` bytes: the download continues after them
    Partial {
        /// Bytes already there
        len: u64,
    },
    /// The whole file: nothing left to fetch
    Complete,
    /// Something else: the download starts from the beginning
    Different,
}

/// A download, ready to run with [`Link::download`]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadPlan {
    /// Path on the board
    pub remote: String,
    /// Where the file goes
    pub local: PathBuf,
    /// Size of the file on the board, and so of the finished local file
    pub size: u64,
    /// What the local file holds now
    pub local_copy: LocalCopy,
}

impl DownloadPlan {
    /// Offset at which fetching starts
    pub fn resume_at(&self) -> u64 {
        match self.local_copy {
            LocalCopy::New | LocalCopy::Different => 0,
            LocalCopy::Partial { len } => len,
            LocalCopy::Complete => self.size,
        }
    }

    /// Bytes still to fetch
    pub fn remaining(&self) -> u64 {
        self.size - self.resume_at()
    }
}

/// How far a download has come
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    /// Bytes of the file that are in the local file
    pub done: u64,
    /// Size of the file
    pub total: u64,
}

/// A finished, checked download
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Downloaded {
    /// Size of the file
    pub size: u64,
    /// Bytes fetched this time; less than `size` after a resume
    pub fetched: u64,
}

/// Why a download failed. The part that arrived stays in the local file
#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    /// A request to the board failed
    #[error(transparent)]
    Link(#[from] LinkError),
    /// The local file could not be read or written
    #[error("{}: {source}", path.display())]
    Local {
        /// The local file
        path: PathBuf,
        /// Why
        #[source]
        source: io::Error,
    },
    /// The file on the board got shorter while it was downloaded
    #[error("the file on the board ends after {at} bytes, before its size of {size} bytes")]
    Truncated {
        /// Where the board's file ended
        at: u64,
        /// Its size when the download was planned
        size: u64,
    },
    /// The finished local file differs from the one on the board
    #[error(
        "the download differs from the file on the board (CRC32 {local:08x} here, {board:08x} there)"
    )]
    Mismatch {
        /// CRC32 of the local file
        local: u32,
        /// CRC32 of the file on the board
        board: u32,
    },
    /// The progress callback asked to stop
    #[error("download cancelled")]
    Cancelled,
}

impl Link {
    /// Plans the download of `remote` (a path on the board, see
    /// [`CardFile::path`](super::CardFile::path)) into `local`.
    ///
    /// With [`IfExists::Resume`], a local file that is already there is
    /// compared with the board's file; that asks the board for a CRC32 over
    /// as many bytes as the local file has.
    pub fn plan_download(
        &self,
        remote: &str,
        local: &Path,
        if_exists: IfExists,
    ) -> Result<DownloadPlan, DownloadError> {
        let size = self.file_size(remote)?;
        let local_copy = match if_exists {
            IfExists::Resume => self.compare_local_copy(remote, local, size)?,
            IfExists::Replace => LocalCopy::New,
        };

        Ok(DownloadPlan {
            remote: remote.to_owned(),
            local: local.to_owned(),
            size,
            local_copy,
        })
    }

    /// Runs a planned download: fetches what is missing, then checks the
    /// whole local file against the board's CRC32.
    ///
    /// `progress` is called after every chunk; [`ControlFlow::Break`]
    /// stops the download with [`DownloadError::Cancelled`]. After the last
    /// chunk (`done == total`) comes the CRC32 check, which takes the board
    /// about a second per MiB. A plan whose
    /// local copy is [`LocalCopy::Complete`] was checked when it was made,
    /// so nothing is sent.
    pub fn download(
        &self,
        plan: &DownloadPlan,
        progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<Downloaded, DownloadError> {
        if plan.local_copy != LocalCopy::Complete {
            self.fetch(plan, progress)?;
            self.verify(plan)?;
        }

        Ok(Downloaded {
            size: plan.size,
            fetched: plan.remaining(),
        })
    }

    /// What the local file holds of the board's `size` bytes of `remote`
    fn compare_local_copy(
        &self,
        remote: &str,
        local: &Path,
        size: u64,
    ) -> Result<LocalCopy, DownloadError> {
        let len = match std::fs::metadata(local) {
            Ok(meta) => meta.len(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LocalCopy::New),
            Err(e) => return Err(local_error(local)(e)),
        };

        if len == 0 {
            return Ok(LocalCopy::New);
        }
        if len > size {
            return Ok(LocalCopy::Different);
        }

        let local_crc = crc32_of_file(local, len).map_err(local_error(local))?;
        let board_crc = self.file_crc32(remote, 0, len)?;
        Ok(match (local_crc == board_crc, len == size) {
            (false, _) => LocalCopy::Different,
            (true, true) => LocalCopy::Complete,
            (true, false) => LocalCopy::Partial { len },
        })
    }

    /// Fetches the chunks from [`DownloadPlan::resume_at`] to the end and
    /// writes them to the local file
    fn fetch(
        &self,
        plan: &DownloadPlan,
        progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<(), DownloadError> {
        let to_local = local_error(&plan.local);
        let mut offset = plan.resume_at();
        let mut file = open_at(&plan.local, offset).map_err(&to_local)?;

        while offset < plan.size {
            let mut chunk = self.read_chunk(&plan.remote, offset)?;
            if chunk.is_empty() {
                return Err(DownloadError::Truncated {
                    at: offset,
                    size: plan.size,
                });
            }

            // A file that grew since the plan is fetched up to its planned size
            let left = plan.size - offset;
            if chunk.len() as u64 > left {
                chunk.truncate(left as usize);
            }

            file.write_all(&chunk).map_err(&to_local)?;
            offset += chunk.len() as u64;

            let now = DownloadProgress {
                done: offset,
                total: plan.size,
            };
            if progress(now).is_break() {
                return Err(DownloadError::Cancelled);
            }
        }

        file.sync_all().map_err(&to_local)?;
        if let Err(e) = self.close_file() {
            // Harmless: the board closes it by itself after a few seconds
            tracing::debug!("closing {} on the board: {e}", plan.remote);
        }
        Ok(())
    }

    /// Compares the CRC32 of the whole local file with the board's
    fn verify(&self, plan: &DownloadPlan) -> Result<(), DownloadError> {
        let local = crc32_of_file(&plan.local, plan.size).map_err(local_error(&plan.local))?;
        let board = self.file_crc32(&plan.remote, 0, plan.size)?;
        if local != board {
            return Err(DownloadError::Mismatch { local, board });
        }
        Ok(())
    }
}

/// Opens `path` for writing at `offset`, creating it if needed and
/// dropping anything after `offset`
fn open_at(path: &Path, offset: u64) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.set_len(offset)?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(file)
}

/// CRC32 of the first `len` bytes of a local file
fn crc32_of_file(path: &Path, len: u64) -> io::Result<u32> {
    let mut reader = File::open(path)?.take(len);
    let mut hasher = crc32fast::Hasher::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(hasher.finalize());
        }
        hasher.update(&buffer[..read]);
    }
}

/// Turns an I/O error on the local file `path` into a [`DownloadError`]
fn local_error(path: &Path) -> impl Fn(io::Error) -> DownloadError + '_ {
    move |source| DownloadError::Local {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(size: u64, local_copy: LocalCopy) -> DownloadPlan {
        DownloadPlan {
            remote: "/MMC:/LOGS/LOG.0000".into(),
            local: "LOG.0000".into(),
            size,
            local_copy,
        }
    }

    #[test]
    fn resumes_after_a_partial_copy() {
        let p = plan(1000, LocalCopy::Partial { len: 400 });
        assert_eq!((p.resume_at(), p.remaining()), (400, 600));
    }

    #[test]
    fn starts_over_unless_the_copy_is_the_start_of_the_file() {
        for copy in [LocalCopy::New, LocalCopy::Different] {
            let p = plan(1000, copy);
            assert_eq!((p.resume_at(), p.remaining()), (0, 1000));
        }
    }

    #[test]
    fn complete_copy_has_nothing_left() {
        let p = plan(1000, LocalCopy::Complete);
        assert_eq!(p.remaining(), 0);
    }

    #[test]
    fn crc_of_a_file_prefix() {
        let dir = std::env::temp_dir().join(format!("aurora-link-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crc");
        std::fs::write(&path, b"123456789 and more").unwrap();

        // The standard check value of CRC-32 (IEEE): crc32("123456789")
        assert_eq!(crc32_of_file(&path, 9).unwrap(), 0xcbf4_3926);
        assert_eq!(crc32_of_file(&path, 0).unwrap(), 0);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn open_at_keeps_the_start_and_drops_the_rest() {
        let dir = std::env::temp_dir().join(format!("aurora-link-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("partial");
        std::fs::write(&path, b"keep this, not that").unwrap();

        let mut file = open_at(&path, 10).unwrap();
        file.write_all(b" and this").unwrap();
        drop(file);
        assert_eq!(std::fs::read(&path).unwrap(), b"keep this, and this");

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
