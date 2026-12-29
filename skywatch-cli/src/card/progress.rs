//! The live progress line of a download, redrawn in place on stderr:
//!
//! ```text
//! flight_0.bin  [########            ]  41%  1.9 MiB / 4.7 MiB  31.2 KiB/s  1:30 min left
//! ```
//!
//! Once the last chunk is in, the download checks the CRC32, which takes
//! the board a few seconds for a large file; the line says so meanwhile.

use std::io::{IsTerminal, Write};
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use aurora_link::DownloadProgress;

use crate::format;

/// Width of the bar, in characters.
const BAR_WIDTH: usize = 20;
/// Redraw at most this often, so a fast download doesn't flood the terminal.
const REDRAW_EVERY: Duration = Duration::from_millis(200);

/// Progress of one file's download.
pub struct ProgressLine {
    name: String,
    /// Off when stderr is no terminal (piped, or a log file).
    visible: bool,
    started: Instant,
    /// Bytes that were there before this download started.
    resumed_at: u64,
    last_drawn: Option<Instant>,
}

impl ProgressLine {
    /// A line for the file `name`. `quiet` hides it, e.g. for `--json`.
    pub fn new(name: &str, quiet: bool) -> Self {
        Self {
            name: name.to_owned(),
            visible: !quiet && std::io::stderr().is_terminal(),
            started: Instant::now(),
            resumed_at: 0,
            last_drawn: None,
        }
    }

    /// Shows what is happening before the download starts.
    pub fn status(&mut self, text: &str) {
        if self.visible {
            eprint!("\r{}  {text}...\x1b[K", self.name);
            let _ = std::io::stderr().flush();
            self.last_drawn = Some(Instant::now());
        }
    }

    /// The download starts now, at byte `resumed_at`: the rate counts from
    /// here.
    pub fn start(&mut self, resumed_at: u64) {
        self.started = Instant::now();
        self.resumed_at = resumed_at;
    }

    /// Shows the new progress. Never stops the download.
    pub fn update(&mut self, progress: DownloadProgress) -> ControlFlow<()> {
        let finished = progress.done >= progress.total;
        let due = self
            .last_drawn
            .is_none_or(|at| at.elapsed() >= REDRAW_EVERY);
        if finished {
            self.status("checking the checksum");
        } else if self.visible && due {
            self.draw(progress);
            self.last_drawn = Some(Instant::now());
        }
        ControlFlow::Continue(())
    }

    /// Removes the line, to make room for the result.
    pub fn clear(&mut self) {
        if self.visible && self.last_drawn.is_some() {
            eprint!("\r\x1b[K");
            let _ = std::io::stderr().flush();
            self.last_drawn = None;
        }
    }

    fn draw(&self, progress: DownloadProgress) {
        let fraction = if progress.total == 0 {
            1.0
        } else {
            progress.done as f64 / progress.total as f64
        };
        let filled = (fraction * BAR_WIDTH as f64).round() as usize;
        let bar = format!("{}{}", "#".repeat(filled), " ".repeat(BAR_WIDTH - filled));

        let mut line = format!(
            "{}  [{bar}]  {:3.0}%  {} / {}",
            self.name,
            fraction * 100.0,
            format::bytes(progress.done),
            format::bytes(progress.total),
        );
        if let Some(rate) = self.rate(progress) {
            let left = (progress.total - progress.done) as f64 / rate;
            line += &format!(
                "  {}/s  {} left",
                format::bytes(rate as u64),
                format::duration(Duration::from_secs_f64(left))
            );
        }

        eprint!("\r{line}\x1b[K");
        let _ = std::io::stderr().flush();
    }

    /// Bytes per second fetched so far, once there is enough to tell.
    fn rate(&self, progress: DownloadProgress) -> Option<f64> {
        let elapsed = self.started.elapsed().as_secs_f64();
        let fetched = progress.done - self.resumed_at;
        (elapsed > 0.5 && fetched > 0).then(|| fetched as f64 / elapsed)
    }
}
