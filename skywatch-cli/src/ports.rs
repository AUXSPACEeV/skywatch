//! `ports`: serial ports that might be a flight computer.

use anyhow::Result;
use aurora_link::PortInfo;

use crate::Global;

#[derive(clap::Args)]
pub struct Args {
    /// Also list ports that aren't USB (ttyS*)
    #[arg(long)]
    all: bool,
}

pub fn run(global: &Global, args: &Args) -> Result<()> {
    let ports: Vec<PortInfo> = aurora_link::list_ports()
        .into_iter()
        .filter(|p| args.all || p.usb_id.is_some())
        .collect();
    if global.json {
        for p in &ports {
            println!("{}", serde_json::to_string(p)?);
        }
        return Ok(());
    }
    if ports.is_empty() {
        println!("no USB serial ports (--all lists every port)");
    }
    for p in &ports {
        let id = p
            .usb_id
            .map(|(v, d)| format!("{v:04x}:{d:04x}"))
            .unwrap_or_else(|| "-".into());
        let mark = if p.esp32_usb_jtag { "*" } else { " " };
        println!(
            "{mark} {:<14} {id:<10} {}",
            p.path,
            p.description.as_deref().unwrap_or("")
        );
        if let Some(link) = &p.by_id {
            println!("  {:<14} {}", "", link.display());
        }
    }
    if ports.iter().any(|p| p.esp32_usb_jtag) {
        println!("\n* ESP32-S3 USB-Serial-JTAG (AUX-Core, micrometer)");
    }
    Ok(())
}
