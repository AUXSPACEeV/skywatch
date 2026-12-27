//! `ping`: round trips of `os echo`.

use anyhow::{Context, Result};

use crate::Global;
use crate::connect::connect;

#[derive(clap::Args)]
pub struct Args {
    /// Bytes of text per echo; over ~90 the request spans several lines
    #[arg(long, default_value_t = 16)]
    size: usize,
    /// Number of echoes
    #[arg(short = 'n', long, default_value_t = 4)]
    count: u32,
}

pub fn run(global: &Global, args: &Args) -> Result<()> {
    let link = connect(global)?;
    let (size, count) = (args.size, args.count);
    let mut rtts = Vec::new();
    for i in 0..count {
        let rtt = link
            .ping(size)
            .with_context(|| format!("echo {} of {count}", i + 1))?;
        rtts.push(rtt);
        if global.json {
            println!(
                "{}",
                serde_json::json!({"seq": i, "bytes": size, "rtt_ms": rtt.as_secs_f64() * 1e3})
            );
        } else {
            println!(
                "{size} bytes from {}: {:.1} ms",
                link.path(),
                rtt.as_secs_f64() * 1e3
            );
        }
    }
    if !global.json && !rtts.is_empty() {
        let ms: Vec<f64> = rtts.iter().map(|d| d.as_secs_f64() * 1e3).collect();
        let min = ms.iter().copied().fold(f64::INFINITY, f64::min);
        let max = ms.iter().copied().fold(0.0, f64::max);
        let avg = ms.iter().sum::<f64>() / ms.len() as f64;
        println!("{count} echoes: min {min:.1} / avg {avg:.1} / max {max:.1} ms");
    }
    Ok(())
}
