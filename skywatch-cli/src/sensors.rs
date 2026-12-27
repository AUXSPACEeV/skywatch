//! `sensors`: the latest sample of every source, once or polled.

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use aurora_link::{Link, LinkError, Sensors};

use crate::Global;
use crate::connect::connect;
use crate::format::{age, hms, opt};

#[derive(clap::Args)]
pub struct Args {
    /// Keep polling
    #[arg(short, long)]
    watch: bool,
    /// Polls per second with --watch
    #[arg(long, default_value_t = 10.0)]
    rate: f64,
    /// Stop after this many polls with --watch (0: until interrupted)
    #[arg(short = 'n', long, default_value_t = 0)]
    count: u64,
}

pub fn run(global: &Global, args: &Args) -> Result<()> {
    let link = connect(global)?;
    if args.watch {
        return watch(&link, global, args.rate, args.count);
    }
    let s = link.sensors()?;
    if global.json {
        println!("{}", serde_json::to_string(&s)?);
    } else {
        print_sensors(&s);
    }
    Ok(())
}

fn print_sensors(s: &Sensors) {
    let dash = || vec!["-".to_string()];
    row("Uptime", &[hms(s.uptime_ms)], "", "");
    match &s.imu {
        Some(imu) => {
            let a = imu.accel_mps2();
            let g = imu.gyro_radps();
            row(
                "Accel",
                &a.map(|x| format!("{x:.3}")),
                "m/s²",
                &age(imu.age_ms),
            );
            row("Gyro", &g.map(|x| format!("{x:.3}")), "rad/s", "");
        }
        None => row("IMU", &dash(), "", ""),
    }
    match &s.baro {
        Some(b) => {
            let p = format!("{:.1}", b.pressure_pa() / 100.0);
            row("Pressure", &[p], "hPa", &age(b.age_ms));
            row(
                "Temperature",
                &[format!("{:.2}", b.temperature_c())],
                "°C",
                "",
            );
        }
        None => row("Baro", &dash(), "", ""),
    }
    match &s.flight {
        Some(f) => {
            let o = f.orientation_deg();
            row("Altitude", &[opt(f.altitude_m(), 2)], "m", &age(f.age_ms));
            row("Vert. speed", &[opt(f.velocity_mps(), 2)], "m/s", "");
            row("Acceleration", &[opt(f.acceleration_mps2(), 2)], "m/s²", "");
            row("Vert. accel", &[opt(f.accel_vert_mps2(), 2)], "m/s²", "");
            row(
                "Orientation",
                &o.map(|x| opt(x, 1)),
                "°",
                if f.calibrated {
                    "calibrated"
                } else {
                    "not calibrated"
                },
            );
        }
        None => row("Flight", &dash(), "", "(state machine not started)"),
    }
    match &s.vbat {
        Some(v) => row(
            "Battery",
            &[format!("{:.2}", v.voltage_v())],
            "V",
            &age(v.age_ms),
        ),
        None => row("Battery", &dash(), "", "(no battery source in this build)"),
    }
}

/// One status line: label, up to three right-aligned value columns, unit,
/// note. Fixed widths so `watch` output doesn't jitter between refreshes.
fn row(label: &str, vals: &[String], unit: &str, note: &str) {
    let mut cols = String::new();
    for i in 0..3 {
        cols += &format!("{:>9}", vals.get(i).map(String::as_str).unwrap_or(""));
    }
    let line = format!("{label:<13}{cols}  {unit:<6} {note}");
    println!("{}", line.trim_end());
}

fn watch(link: &Link, global: &Global, rate: f64, count: u64) -> Result<()> {
    if !(rate > 0.0 && rate <= 200.0) {
        bail!("--rate must be between 0 and 200");
    }
    let period = Duration::from_secs_f64(1.0 / rate);
    let start = Instant::now();
    let mut next = start;
    let mut polls = 0u64;
    let mut errors = 0u64;
    let mut rtt_sum = Duration::ZERO;

    if !global.json {
        println!(
            "{:>9} {:>8} {:>7} {:>7} {:>8} {:>8} {:>8} {:>9} {:>6}",
            "uptime s", "alt m", "v m/s", "|a|", "ax", "ay", "az", "p hPa", "T °C"
        );
    }

    while count == 0 || polls < count {
        let t0 = Instant::now();
        match link.sensors() {
            Ok(s) => {
                rtt_sum += t0.elapsed();
                if global.json {
                    println!("{}", serde_json::to_string(&s)?);
                } else {
                    print_watch_row(&s);
                }
            }
            Err(e @ (LinkError::Disconnected | LinkError::Open { .. })) => return Err(e.into()),
            Err(e) => {
                errors += 1;
                eprintln!("poll {polls}: {e}");
            }
        }
        polls += 1;

        next += period;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            // Falling behind: don't try to catch up with a burst.
            next = now;
        }
    }

    let secs = start.elapsed().as_secs_f64();
    let ok = polls - errors;
    eprintln!(
        "{polls} polls in {secs:.1} s ({:.1}/s), {errors} failed, mean round trip {:.1} ms",
        polls as f64 / secs,
        if ok > 0 {
            rtt_sum.as_secs_f64() * 1e3 / ok as f64
        } else {
            0.0
        }
    );
    if errors > 0 {
        bail!("{errors} of {polls} polls failed");
    }
    Ok(())
}

fn print_watch_row(s: &Sensors) {
    let f = s.flight.as_ref();
    let a = s.imu.as_ref().map(|i| i.accel_mps2());
    let b = s.baro.as_ref();
    println!(
        "{:>9.3} {:>8} {:>7} {:>7} {:>8} {:>8} {:>8} {:>9} {:>6}",
        s.uptime_ms as f64 / 1000.0,
        opt(f.and_then(|f| f.altitude_m()), 2),
        opt(f.and_then(|f| f.velocity_mps()), 2),
        opt(f.and_then(|f| f.acceleration_mps2()), 2),
        opt(a.map(|a| a[0]), 3),
        opt(a.map(|a| a[1]), 3),
        opt(a.map(|a| a[2]), 3),
        opt(b.map(|b| b.pressure_pa() / 100.0), 1),
        opt(b.map(|b| b.temperature_c()), 1),
    );
}
