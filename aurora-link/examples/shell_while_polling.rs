//! Checks that SMP and the shell share the port cleanly: polls `sensors` at
//! 50 Hz while sending a read-only shell command, and prints both results.
//!
//! ```text
//! cargo run -p aurora-link --example shell_while_polling -- /dev/ttyACM1
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use aurora_link::{Link, LinkOptions};

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: shell_while_polling <port> [shell command]");
    let command = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "state_machine status".into());

    let link = Arc::new(Link::open(&path, &LinkOptions::default()).expect("open"));
    let stop = Arc::new(AtomicBool::new(false));
    let (ok, failed) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));

    let poller = {
        let (link, stop, ok, failed) = (link.clone(), stop.clone(), ok.clone(), failed.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match link.sensors() {
                    Ok(_) => ok.fetch_add(1, Ordering::Relaxed),
                    Err(e) => {
                        eprintln!("poll failed: {e}");
                        failed.fetch_add(1, Ordering::Relaxed)
                    }
                };
                std::thread::sleep(Duration::from_millis(20));
            }
        })
    };

    // Let polling get going, then type the command.
    std::thread::sleep(Duration::from_millis(300));
    link.shell()
        .write(format!("{command}\r").as_bytes())
        .expect("shell write");

    let mut out = Vec::new();
    let until = Instant::now() + Duration::from_secs(2);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        if let Ok(chunk) = link.shell().output().recv_timeout(left) {
            out.extend_from_slice(&chunk);
        }
    }
    stop.store(true, Ordering::Relaxed);
    poller.join().unwrap();

    println!("--- shell output ({} bytes) ---", out.len());
    println!("{}", String::from_utf8_lossy(&out));
    println!(
        "--- {} polls ok, {} failed ---",
        ok.load(Ordering::Relaxed),
        failed.load(Ordering::Relaxed)
    );
    let stray = out.iter().filter(|&&b| b == 0x06 || b == 0x04).count();
    println!("SMP header bytes leaked into shell output: {stray}");
}
