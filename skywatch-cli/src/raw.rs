//! `raw` (hidden): any SMP command, JSON in and out. For debugging.

use anyhow::{Context, Result};
use aurora_link::aurora::RawCmd;

use crate::Global;
use crate::connect::connect;

#[derive(clap::Args)]
pub struct Args {
    /// SMP group (64: aurora, 0: OS, 1: image, 8: file)
    group: u16,
    /// Command ID
    id: u8,
    /// Send as a write instead of a read
    #[arg(long)]
    write: bool,
    /// Request payload as JSON (default: {})
    #[arg(long, default_value = "{}")]
    payload: String,
}

pub fn run(global: &Global, args: &Args) -> Result<()> {
    let json: serde_json::Value =
        serde_json::from_str(&args.payload).context("--payload is not JSON")?;
    let payload = aurora_link::ciborium::Value::serialized(&json).context("--payload")?;
    let cmd = RawCmd {
        write: args.write,
        group: args.group,
        id: args.id,
        payload,
    };
    let rsp = connect(global)?.raw(&cmd)?;
    println!("{}", serde_json::to_string_pretty(&rsp)?);
    Ok(())
}
