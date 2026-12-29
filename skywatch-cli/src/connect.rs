//! Opening the link: which port, which options.

use std::time::Duration;

use anyhow::{Result, bail};
use aurora_link::{Link, LinkOptions, PortInfo};

use crate::Global;

/// Opens the link on `--port`, or on the only flight computer port there is.
pub fn connect(global: &Global) -> Result<Link> {
    let path = match &global.port {
        Some(p) => p.clone(),
        None => pick_port()?,
    };
    let opts = LinkOptions {
        timeout: Duration::from_millis(global.timeout),
        retries: global.retries,
        line_gap: Duration::from_millis(global.line_gap),
        ..LinkOptions::default()
    };
    Ok(Link::open(&path, &opts)?)
}

/// The only ESP32-S3 USB-Serial-JTAG port, by its stable by-id name if
/// there is one.
fn pick_port() -> Result<String> {
    let candidates: Vec<PortInfo> = aurora_link::list_ports()
        .into_iter()
        .filter(|p| p.esp32_usb_jtag)
        .collect();
    match candidates.as_slice() {
        [one] => Ok(one
            .by_id
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| one.path.clone())),
        [] => bail!("no ESP32-S3 USB port found. Give one with --port (see `skywatch-cli ports`)"),
        _ => bail!(
            "several ESP32-S3 USB ports found ({}); pick one with --port",
            candidates
                .iter()
                .map(|p| p.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}
