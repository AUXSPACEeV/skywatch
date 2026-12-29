//! Link to AURORA over SMP (MCUmgr).
//!
//! [`Link::open`] opens the serial port the flight computer's shell runs on.
//! SMP requests go through [`mcumgr-toolkit`](mcumgr_toolkit); shell output
//! on the same port is kept apart and available from [`Link::shell`].
//!
//! The calls block until the device answers or the timeout runs out. A GUI
//! should make them from a worker thread.

pub mod aurora;
pub mod card;
mod port;

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use mcumgr_toolkit::MCUmgrClient;
use mcumgr_toolkit::client::MCUmgrClientError;
use mcumgr_toolkit::commands::McuMgrCommand;
use mcumgr_toolkit::commands::image::ImageState;
use mcumgr_toolkit::connection::ExecuteError;
use mcumgr_toolkit::smp_errors::DeviceError;
use mcumgr_toolkit::transport::{ReceiveError, SendError};

pub use aurora::{
    AuroraErr, FlightState, ImageStatus, Sensors, State, ThresholdError, ThresholdField,
    ThresholdInfo, ThresholdValues, Thresholds, ThresholdsWrite, ThresholdsWritten,
};
pub use card::{
    CardDir, CardFile, DownloadError, DownloadPlan, DownloadProgress, Downloaded, FileKind, FsErr,
    IfExists, LocalCopy,
};
pub use ciborium;
pub use mcumgr_toolkit;
pub use port::Shell;

/// How to talk to the device
#[derive(Debug, Clone)]
pub struct LinkOptions {
    /// Baud rate. USB ports (ESP32-S3 USB-Serial-JTAG, CDC ACM) ignore it
    pub baud: u32,
    /// Response timeout
    pub timeout: Duration,
    /// How often a request is resent after a timeout or a corrupt response
    pub retries: u8,
    /// Pause between the lines of one SMP request, so the device's two shell
    /// line buffers don't overflow. TODO: try fix in firmware
    pub line_gap: Duration,
    /// Largest SMP packet sent to the device (uploads use it for their
    /// chunk size). Must not exceed the device's
    /// `CONFIG_MCUMGR_TRANSPORT_NETBUF_SIZE`.
    /// `None` keeps mcumgr-toolkit's default of 384
    pub frame_size: Option<usize>,
    /// SMP group of the aurora commands (`CONFIG_AURORA_MGMT_GROUP_ID`)
    pub aurora_group: u16,
}

impl Default for LinkOptions {
    fn default() -> Self {
        Self {
            baud: 115_200,
            timeout: Duration::from_secs(1),
            retries: 2,
            line_gap: Duration::from_millis(5),
            frame_size: None,
            aurora_group: aurora::GROUP_ID,
        }
    }
}

/// An error the device sent back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceErr {
    /// A generic MCUmgr code (`rc`, `enum mcumgr_err_t`)
    Mgmt(i32),
    /// An error of the aurora group
    Aurora(AuroraErr),
    /// An error of MCUmgr's file group
    Fs(FsErr),
    /// A group error (`err: {group, rc}`) of another group, or an unknown
    /// aurora or file group code
    Group {
        /// SMP group
        group: u16,
        /// The group's error code
        rc: i32,
    },
}

/// `MGMT_ERR_EBADSTATE`: what the flight lock answers to a refused write
pub const MGMT_ERR_EBADSTATE: i32 = 6;
/// `MGMT_ERR_ENOTSUP`: the firmware doesn't have the command
pub const MGMT_ERR_ENOTSUP: i32 = 8;
/// `MGMT_ERR_EACCESSDENIED`: e.g. a file outside the exposed directories
pub const MGMT_ERR_EACCESSDENIED: i32 = 11;

fn mgmt_err_name(rc: i32) -> &'static str {
    match rc {
        1 => "EUNKNOWN",
        2 => "ENOMEM",
        3 => "EINVAL",
        4 => "ETIMEOUT",
        5 => "ENOENT",
        6 => "EBADSTATE",
        7 => "EMSGSIZE",
        8 => "ENOTSUP",
        9 => "ECORRUPT",
        10 => "EBUSY",
        11 => "EACCESSDENIED",
        _ => "?",
    }
}

impl std::fmt::Display for DeviceErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Writes and SD card reads; the caller knows which, and why
            Self::Mgmt(MGMT_ERR_EBADSTATE) => {
                write!(f, "refused in this flight state (rc 6, EBADSTATE)")
            }
            Self::Mgmt(MGMT_ERR_ENOTSUP) => {
                write!(f, "not supported by this firmware (rc 8, ENOTSUP)")
            }
            Self::Mgmt(MGMT_ERR_EACCESSDENIED) => write!(f, "access denied (rc 11, EACCESSDENIED)"),
            Self::Mgmt(rc) => write!(f, "rc {rc} ({})", mgmt_err_name(*rc)),
            Self::Aurora(e) => write!(f, "{}", e.describe()),
            Self::Fs(e) => write!(f, "{}", e.describe()),
            Self::Group { group, rc } => write!(f, "group {group} error {rc}"),
        }
    }
}

/// Why a call failed
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    /// The port could not be opened.
    #[error("cannot open {path}: {source}")]
    Open {
        /// The port
        path: String,
        /// Why
        #[source]
        source: serialport::Error,
    },
    /// The device answered with an error
    #[error("the device answered: {0}")]
    Device(DeviceErr),
    /// No (valid) answer within the timeout, retries included
    #[error("no response from the device")]
    Timeout,
    /// The port went away (cable pulled, board reset into the ROM loader)
    #[error("connection lost")]
    Disconnected,
    /// Anything else from the SMP layer
    #[error(transparent)]
    Smp(MCUmgrClientError),
}

impl LinkError {
    /// The flight lock (or the state machine) refused a write
    pub fn is_refused(&self) -> bool {
        matches!(self, Self::Device(DeviceErr::Mgmt(MGMT_ERR_EBADSTATE)))
    }

    /// A response that doesn't fit the request
    pub(crate) fn unexpected_response() -> Self {
        Self::Smp(MCUmgrClientError::ExecuteError(
            ExecuteError::ReceiveFailed(ReceiveError::UnexpectedResponse),
        ))
    }

    fn from_smp(e: MCUmgrClientError, aurora_group: u16) -> Self {
        let MCUmgrClientError::ExecuteError(exec) = e else {
            return Self::Smp(e);
        };
        match exec {
            ExecuteError::ErrorResponse(DeviceError::V1 { rc, .. }) => {
                Self::Device(DeviceErr::Mgmt(rc))
            }
            ExecuteError::ErrorResponse(DeviceError::V2 { group, rc }) => {
                Self::Device(DeviceErr::from_group(group, rc, aurora_group))
            }
            ExecuteError::ReceiveFailed(ReceiveError::Timeout)
            | ExecuteError::SendFailed(SendError::Timeout) => Self::Timeout,
            ExecuteError::ReceiveFailed(ReceiveError::TransportError(t))
            | ExecuteError::SendFailed(SendError::TransportError(t))
                if is_disconnect(&*t) =>
            {
                Self::Disconnected
            }
            other => Self::Smp(MCUmgrClientError::ExecuteError(other)),
        }
    }
}

impl DeviceErr {
    /// Maps a group error (`err: {group, rc}`) to the group's codes
    fn from_group(group: u16, rc: i32, aurora_group: u16) -> Self {
        let known = if group == aurora_group {
            AuroraErr::from_rc(rc).map(Self::Aurora)
        } else if group == card::FS_GROUP {
            FsErr::from_rc(rc).map(Self::Fs)
        } else {
            None
        };
        known.unwrap_or(Self::Group { group, rc })
    }
}

fn is_disconnect(e: &(dyn std::error::Error + 'static)) -> bool {
    e.downcast_ref::<io::Error>().is_some_and(|io| {
        matches!(
            io.kind(),
            io::ErrorKind::BrokenPipe
                | io::ErrorKind::NotConnected
                | io::ErrorKind::UnexpectedEof
                | io::ErrorKind::ConnectionReset
        )
    })
}

/// A connection to the flight computer.
pub struct Link {
    client: MCUmgrClient,
    shell: Shell,
    aurora_group: u16,
    /// Response timeout of every request, unless one asks for longer
    timeout: Duration,
    path: String,
    // Last: stops the reader thread after everything that uses the port
    _reader: port::Reader,
}

impl Link {
    /// Opens the port. Nothing is sent yet: call [`Link::ping`] or
    /// [`Link::state`] to see whether a flight computer answers
    pub fn open(path: &str, opts: &LinkOptions) -> Result<Self, LinkError> {
        let (pipe, shell, reader) =
            port::open(path, opts.baud, opts.line_gap).map_err(|source| LinkError::Open {
                path: path.to_owned(),
                source,
            })?;

        let client = MCUmgrClient::new_from_serial(pipe);
        client.set_timeout(opts.timeout).map_err(LinkError::Smp)?;
        client.set_retries(opts.retries);
        if let Some(size) = opts.frame_size {
            client.set_frame_size(size);
        }

        Ok(Self {
            client,
            shell,
            aurora_group: opts.aurora_group,
            timeout: opts.timeout,
            path: path.to_owned(),
            _reader: reader,
        })
    }

    /// The port this link is on
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The shell on the same port
    pub fn shell(&self) -> &Shell {
        &self.shell
    }

    /// The SMP client, for the stock groups (image, file, OS)
    pub fn client(&self) -> &MCUmgrClient {
        &self.client
    }

    fn map<T>(&self, r: Result<T, MCUmgrClientError>) -> Result<T, LinkError> {
        r.map_err(|e| LinkError::from_smp(e, self.aurora_group))
    }

    /// `os echo`: sends `msg` and returns what came back. The flight lock
    /// lets it through in every state
    pub fn echo(&self, msg: &str) -> Result<String, LinkError> {
        self.map(self.client.os_echo(msg))
    }

    /// Round trip of an `os echo` with `size` bytes of text
    pub fn ping(&self, size: usize) -> Result<Duration, LinkError> {
        let msg: String = (0..size).map(|i| (b'a' + (i % 26) as u8) as char).collect();
        let start = Instant::now();
        let back = self.echo(&msg)?;
        let rtt = start.elapsed();
        if back != msg {
            return Err(LinkError::unexpected_response());
        }
        Ok(rtt)
    }

    /// Sends a command and decodes its response
    fn run<C: McuMgrCommand>(&self, cmd: &C) -> Result<C::Response, LinkError> {
        self.map(self.client.raw_command(cmd))
    }

    /// Runs `request` with a longer response timeout, for requests the
    /// device takes long to answer. The usual timeout applies again after it
    fn with_timeout<T>(
        &self,
        timeout: Duration,
        request: impl FnOnce() -> Result<T, LinkError>,
    ) -> Result<T, LinkError> {
        self.client.set_timeout(timeout).map_err(LinkError::Smp)?;
        let result = request();
        self.client
            .set_timeout(self.timeout)
            .map_err(LinkError::Smp)?;
        result
    }

    /// aurora `state`
    pub fn state(&self) -> Result<State, LinkError> {
        self.run(&aurora::StateCmd::new(self.aurora_group))
    }

    /// aurora `sensors`
    pub fn sensors(&self) -> Result<Sensors, LinkError> {
        self.run(&aurora::SensorsCmd::new(self.aurora_group))
    }

    /// aurora `threshold_info`: names, units, limits and factory defaults
    pub fn threshold_info(&self) -> Result<ThresholdInfo, LinkError> {
        self.run(&aurora::ThresholdInfoCmd::new(self.aurora_group))
    }

    /// aurora `thresholds`: the running set
    pub fn thresholds(&self) -> Result<ThresholdValues, LinkError> {
        let read = self.run(&aurora::ThresholdsCmd::new(self.aurora_group))?;
        Ok(read.values)
    }

    /// aurora `thresholds` write. All or nothing: one bad entry rejects the
    /// whole request. Only in `IDLE`; refused with
    /// [`MGMT_ERR_EBADSTATE`] otherwise (also after landing).
    ///
    /// Check the request with [`ThresholdInfo::check`] first: the device's
    /// error doesn't say which field it rejected.
    pub fn write_thresholds(
        &self,
        request: ThresholdsWrite,
    ) -> Result<ThresholdsWritten, LinkError> {
        self.run(&aurora::ThresholdsWriteCmd::new(self.aurora_group, request))
    }

    /// Any command, untyped. Errors in the response are returned as
    /// [`LinkError::Device`] like for the typed calls
    pub fn raw(&self, cmd: &aurora::RawCmd) -> Result<ciborium::Value, LinkError> {
        self.run(cmd)
    }

    /// Image list (MCUmgr image group). `ENOTSUP` on boards without it
    pub fn images(&self) -> Result<Vec<ImageState>, LinkError> {
        self.map(self.client.image_get_state())
    }
}

/// A serial port that might be a flight computer
#[derive(Debug, Clone, serde::Serialize)]
pub struct PortInfo {
    /// Device path, e.g. `/dev/ttyACM0`
    pub path: String,
    /// Stable `/dev/serial/by-id` name, where the system has one
    pub by_id: Option<PathBuf>,
    /// USB vendor and product ID
    pub usb_id: Option<(u16, u16)>,
    /// USB manufacturer and product strings
    pub description: Option<String>,
    /// An ESP32-S3 USB-Serial-JTAG port, where AUX-Core and µMeter run
    /// their shell
    pub esp32_usb_jtag: bool,
}

/// Espressif's USB vendor ID
const ESPRESSIF_VID: u16 = 0x303a;
/// The ESP32-S3's built-in USB-Serial-JTAG
const ESP_USB_JTAG_PID: u16 = 0x1001;

/// Serial ports on this machine, likely flight computers first
pub fn list_ports() -> Vec<PortInfo> {
    let by_id = by_id_links();
    let mut ports: Vec<PortInfo> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let (usb_id, description) = match &p.port_type {
                serialport::SerialPortType::UsbPort(u) => {
                    let desc = [u.manufacturer.as_deref(), u.product.as_deref()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" ");
                    (Some((u.vid, u.pid)), (!desc.is_empty()).then_some(desc))
                }
                _ => (None, None),
            };
            let link = by_id
                .iter()
                .find(|(_, target)| target.as_os_str() == p.port_name.as_str())
                .map(|(l, _)| l.clone());
            PortInfo {
                esp32_usb_jtag: usb_id == Some((ESPRESSIF_VID, ESP_USB_JTAG_PID)),
                path: p.port_name,
                by_id: link,
                usb_id,
                description,
            }
        })
        .collect();
    ports.sort_by_key(|p| (!p.esp32_usb_jtag, p.usb_id.is_none(), p.path.clone()));
    ports
}

/// `/dev/serial/by-id` links and what they point to
fn by_id_links() -> Vec<(PathBuf, PathBuf)> {
    let Ok(dir) = std::fs::read_dir("/dev/serial/by-id") else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| {
            let link = e.path();
            let target = std::fs::canonicalize(&link).ok()?;
            Some((link, target))
        })
        .collect()
}
