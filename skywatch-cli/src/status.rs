//! `status`: flight state, firmware image and uptime.

use anyhow::{Context, Result};
use aurora_link::{DeviceErr, LinkError, State};

use crate::Global;
use crate::connect::connect;
use crate::format::{hex, hms};

pub fn run(global: &Global) -> Result<()> {
    let link = connect(global)?;
    let state = link.state().context("aurora state")?;
    let uptime_ms = link.sensors().map(|s| s.uptime_ms).ok();
    let images = match link.images() {
        Ok(i) => Some(i),
        Err(LinkError::Device(DeviceErr::Mgmt(8))) => None,
        Err(e) => return Err(e).context("image list"),
    };

    if global.json {
        let images_json = images.as_ref().map(|list| {
            list.iter()
                .map(|i| {
                    serde_json::json!({
                        "image": i.image, "slot": i.slot, "version": i.version,
                        "hash": i.hash.as_deref().map(hex),
                        "bootable": i.bootable, "pending": i.pending,
                        "confirmed": i.confirmed, "active": i.active,
                        "permanent": i.permanent,
                    })
                })
                .collect::<Vec<_>>()
        });
        println!(
            "{}",
            serde_json::json!({
                "port": link.path(), "state": state, "uptime_ms": uptime_ms,
                "images": images_json,
            })
        );
        return Ok(());
    }

    println!("Port     {}", link.path());
    println!("State    {}", describe_state(&state));
    if let Some(img) = &state.image {
        println!(
            "Image    {}",
            serde_json::to_value(img)?.as_str().unwrap_or("?")
        );
    }
    if let Some(ms) = uptime_ms {
        println!("Uptime   {}", hms(ms));
    }
    match images {
        None => println!("Slots    (no image management on this board)"),
        Some(list) if list.is_empty() => println!("Slots    (none reported)"),
        Some(list) => {
            println!("Slots");
            for i in list {
                let mut flags = Vec::new();
                for (on, name) in [
                    (i.active, "active"),
                    (i.confirmed, "confirmed"),
                    (i.pending, "pending"),
                    (i.permanent, "permanent"),
                    (!i.bootable, "not bootable"),
                ] {
                    if on {
                        flags.push(name);
                    }
                }
                let hash = i.hash.as_deref().map(hex).unwrap_or_default();
                println!(
                    "  slot {}  {:<12} {:<24} {}",
                    i.slot,
                    i.version,
                    flags.join(" "),
                    &hash[..hash.len().min(16)]
                );
            }
        }
    }
    Ok(())
}

/// The state in one line, e.g. "IDLE (simple backend): on ground, writable".
pub fn describe_state(s: &State) -> String {
    let mut out = format!("{} ({} backend): ", s.state, s.backend_name());
    out += if s.in_flight {
        " in flight"
    } else {
        " on ground"
    };
    out += if s.writable {
        ", writable"
    } else {
        ", writes refused"
    };
    out
}
