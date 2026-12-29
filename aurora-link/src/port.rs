//! The serial port, shared between SMP and the Zephyr shell.
//!
//! AURORA carries SMP inside the shell console: a request or response is a
//! series of lines, each starting with `06 09` (first line of a packet) or
//! `04 14` (continuation), followed by base64 and `\n`. Everything else on the
//! port is shell output.
//!
//! [`open`] starts one reader thread that owns the port and splits the byte
//! stream: SMP lines go to an [`SmpPipe`], which mcumgr-toolkit reads from
//! like a serial port, and the rest goes to the [`Shell`]. Both write through
//! one lock, so a shell keystroke never lands inside an SMP line.
//!
//! The device's shell transport has only two line buffers
//! (`CONFIG_MCUMGR_TRANSPORT_SHELL_RX_BUF_COUNT=2`), so [`SmpPipe`] leaves a
//! short gap between the lines of one request.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TrySendError, bounded, unbounded};
use mcumgr_toolkit::transport::serial::ConfigurableTimeout;
use serialport::SerialPort;

/// First line of an SMP packet.
const HDR_FIRST: [u8; 2] = [0x06, 0x09];
/// Continuation line of an SMP packet.
const HDR_CONT: [u8; 2] = [0x04, 0x14];
/// An SMP line is at most 127 bytes (`MCUMGR_SERIAL_MAX_FRAME`); anything
/// longer without a newline is not one.
const MAX_FRAME_LINE: usize = 256;
/// Shell output chunks buffered for a reader that isn't keeping up; beyond
/// this, shell output is dropped rather than growing without bound.
const SHELL_BACKLOG: usize = 1024;
/// How often the reader thread checks whether it should stop.
const READ_POLL: Duration = Duration::from_millis(20);

/// The write half, shared by SMP and the shell.
struct Writer {
    port: Box<dyn SerialPort>,
    /// When the last SMP line ended, for the gap before the next one.
    last_line: Option<Instant>,
}

type SharedWriter = Arc<Mutex<Writer>>;

/// Keeps the reader thread alive; stops it when dropped.
pub(crate) struct Reader {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Opens `path` and starts the reader thread.
pub(crate) fn open(
    path: &str,
    baud: u32,
    line_gap: Duration,
) -> Result<(SmpPipe, Shell, Reader), serialport::Error> {
    let rx_port = serialport::new(path, baud).timeout(READ_POLL).open()?;
    // Bytes from before we opened the port belong to nobody
    let _ = rx_port.clear(serialport::ClearBuffer::Input);
    let tx_port = rx_port.try_clone()?;

    let writer = Arc::new(Mutex::new(Writer {
        port: tx_port,
        last_line: None,
    }));
    let (smp_tx, smp_rx) = unbounded();
    let (shell_tx, shell_rx) = bounded(SHELL_BACKLOG);
    let stop = Arc::new(AtomicBool::new(false));

    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("aurora-link-rx".into())
            .spawn(move || read_loop(rx_port, smp_tx, shell_tx, &stop))
            .map_err(|e| {
                serialport::Error::new(serialport::ErrorKind::Io(e.kind()), e.to_string())
            })?
    };

    let pipe = SmpPipe {
        writer: writer.clone(),
        rx: smp_rx,
        pending: Vec::new(),
        pos: 0,
        timeout: Duration::from_secs(1),
        line_gap,
    };
    let shell = Shell {
        writer,
        rx: shell_rx,
    };
    let reader = Reader {
        stop,
        thread: Some(thread),
    };
    Ok((pipe, shell, reader))
}

fn read_loop(
    mut port: Box<dyn SerialPort>,
    smp: Sender<Vec<u8>>,
    shell: Sender<Vec<u8>>,
    stop: &AtomicBool,
) {
    let mut demux = Demux::default();
    let mut buf = [0u8; 512];

    while !stop.load(Ordering::Relaxed) {
        match port.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let out = demux.push(&buf[..n]);
                for line in out.smp {
                    // The pipe is gone only when the link is being dropped
                    let _ = smp.send(line);
                }
                if !out.shell.is_empty() {
                    match shell.try_send(out.shell) {
                        Ok(()) | Err(TrySendError::Full(_)) => {}
                        Err(TrySendError::Disconnected(_)) => {}
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                tracing::warn!("serial port read failed: {e}");
                break;
            }
        }
    }
    // Dropping the senders tells the pipe and the shell that the port is gone
}

/// What one chunk of input split into.
#[derive(Default, Debug, PartialEq)]
struct Split {
    /// Complete SMP lines, header included, `\n`-terminated, `\r` removed.
    smp: Vec<Vec<u8>>,
    /// Shell output, in order.
    shell: Vec<u8>,
}

/// Splits the port's byte stream into SMP lines and shell output.
#[derive(Default)]
struct Demux {
    /// `Some` while inside an SMP line.
    frame: Option<Vec<u8>>,
    /// First byte of a possible SMP header, held back until the next byte.
    held: Option<u8>,
}

impl Demux {
    fn push(&mut self, data: &[u8]) -> Split {
        let mut out = Split::default();

        for &b in data {
            if let Some(frame) = &mut self.frame {
                match b {
                    b'\n' => {
                        frame.push(b'\n');
                        out.smp.push(self.frame.take().unwrap());
                    }
                    b'\r' => {}
                    _ if frame.len() >= MAX_FRAME_LINE => {
                        // Not an SMP line after all
                        tracing::debug!("dropping {} bytes of an overlong SMP line", frame.len());
                        self.frame = None;
                    }
                    _ => frame.push(b),
                }
                continue;
            }

            if let Some(first) = self.held.take() {
                if [first, b] == HDR_FIRST || [first, b] == HDR_CONT {
                    let mut frame = Vec::with_capacity(128);
                    frame.extend_from_slice(&[first, b]);
                    self.frame = Some(frame);
                    continue;
                }
                out.shell.push(first);
            }

            if b == HDR_FIRST[0] || b == HDR_CONT[0] {
                self.held = Some(b);
            } else {
                out.shell.push(b);
            }
        }
        out
    }
}

/// SMP's view of the port: reads only SMP lines, writes with a gap between
/// lines. mcumgr-toolkit uses it like a serial port.
pub(crate) struct SmpPipe {
    writer: SharedWriter,
    rx: Receiver<Vec<u8>>,
    pending: Vec<u8>,
    pos: usize,
    timeout: Duration,
    line_gap: Duration,
}

impl Read for SmpPipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.pos >= self.pending.len() {
            self.pending = match self.rx.recv_timeout(self.timeout) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "no SMP response"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "serial port closed",
                    ));
                }
            };
            self.pos = 0;
        }
        let n = buf.len().min(self.pending.len() - self.pos);
        buf[..n].copy_from_slice(&self.pending[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

impl Write for SmpPipe {
    /// mcumgr-toolkit writes each SMP line with one `write_all`, so a call
    /// here is one whole line.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut w = self.writer.lock().unwrap();
        if let Some(last) = w.last_line {
            let since = last.elapsed();
            if since < self.line_gap {
                std::thread::sleep(self.line_gap - since);
            }
        }
        w.port.write_all(buf)?;
        if buf.last() == Some(&b'\n') {
            w.last_line = Some(Instant::now());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.lock().unwrap().port.flush()
    }
}

impl ConfigurableTimeout for SmpPipe {
    fn set_timeout(
        &mut self,
        duration: Duration,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.timeout = duration;
        Ok(())
    }
}

/// The shell's view of the port: everything that isn't SMP.
#[derive(Clone)]
pub struct Shell {
    writer: SharedWriter,
    rx: Receiver<Vec<u8>>,
}

impl Shell {
    /// Shell output as it arrives, in chunks. The channel closes when the
    /// port does. If nobody reads it, old output is dropped once
    /// about a thousand chunks are waiting.
    pub fn output(&self) -> &Receiver<Vec<u8>> {
        &self.rx
    }

    /// Sends bytes to the shell (keystrokes, a command line).
    pub fn write(&self, data: &[u8]) -> io::Result<()> {
        let mut w = self.writer.lock().unwrap();
        w.port.write_all(data)?;
        w.port.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_shell_output_passes() {
        let mut d = Demux::default();
        let out = d.push(b"uart:~$ state_machine status\r\nState: IDLE\r\n");
        assert!(out.smp.is_empty());
        assert_eq!(
            out.shell,
            b"uart:~$ state_machine status\r\nState: IDLE\r\n"
        );
    }

    #[test]
    fn smp_lines_are_split_out() {
        let mut d = Demux::default();
        let mut input = b"prompt> ".to_vec();
        input.extend_from_slice(&[0x06, 0x09]);
        input.extend_from_slice(b"AAEC\r\n");
        input.extend_from_slice(&[0x04, 0x14]);
        input.extend_from_slice(b"BBCD\n");
        input.extend_from_slice(b"after");
        let out = d.push(&input);

        let mut first = vec![0x06, 0x09];
        first.extend_from_slice(b"AAEC\n");
        let mut cont = vec![0x04, 0x14];
        cont.extend_from_slice(b"BBCD\n");
        assert_eq!(out.smp, vec![first, cont]);
        assert_eq!(out.shell, b"prompt> after");
    }

    #[test]
    fn header_split_across_reads() {
        let mut d = Demux::default();
        let a = d.push(&[b'x', 0x06]);
        assert_eq!(a.shell, b"x");
        assert!(a.smp.is_empty());
        let b = d.push(&[0x09, b'Q', b'\n']);
        assert_eq!(b.smp, vec![vec![0x06, 0x09, b'Q', b'\n']]);
        assert!(b.shell.is_empty());
    }

    #[test]
    fn lone_control_bytes_stay_shell() {
        let mut d = Demux::default();
        let out = d.push(&[0x04, b'a', 0x06, 0x06, 0x09, b'\n']);
        assert_eq!(out.shell, vec![0x04, b'a', 0x06]);
        assert_eq!(out.smp, vec![vec![0x06, 0x09, b'\n']]);
    }

    #[test]
    fn overlong_line_is_dropped() {
        let mut d = Demux::default();
        let mut input = vec![0x06, 0x09];
        input.extend(std::iter::repeat_n(b'A', MAX_FRAME_LINE + 10));
        input.extend_from_slice(b"\nok");
        let out = d.push(&input);
        assert!(out.smp.is_empty());
        // The tail after the drop is shell output again
        assert!(out.shell.ends_with(b"\nok"));
    }
}
