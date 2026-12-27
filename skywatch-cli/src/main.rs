//! skywatch-cli: the AURORA ground tool on the command line.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use aurora_link::{Link, LinkError, LinkOptions, PortInfo, Sensors, State};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "Ground tool for AURORA, over SMP")]
struct Cli {
    /// Serial port of the flight computer. Default: the only ESP32-S3
    /// USB-Serial-JTAG port, if there is exactly one
    #[arg(short, long, global = true, env = "SKYWATCH_PORT")]
    port: Option<String>,

    /// Response timeout per request, ms
    #[arg(long, global = true, default_value_t = 1000)]
    timeout: u64,

    /// Resends after a timeout or a corrupt response
    #[arg(long, global = true, default_value_t = 2)]
    retries: u8,

    /// Pause between the lines of one SMP request, ms
    #[arg(long, global = true, default_value_t = 5, hide = true)]
    line_gap: u64,

    /// Print JSON (one object per line) instead of text
    #[arg(long, global = true)]
    json: bool,

    /// Show SMP traffic (-v) or every frame (-vv)
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    verbose: u8,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List serial ports (USB ones; --all for every port)
    Ports {
        /// Also list ports that aren't USB (ttyS*)
        #[arg(long)]
        all: bool,
    },
    /// Check that the flight computer answers (os echo)
    Ping {
        /// Bytes of text per echo; over ~90 the request spans several lines
        #[arg(long, default_value_t = 16)]
        size: usize,
        /// Number of echoes
        #[arg(short = 'n', long, default_value_t = 4)]
        count: u32,
    },
    /// Flight state, firmware image and uptime
    Status,
    /// Latest sensor samples
    Sensors {
        /// Keep polling
        #[arg(short, long)]
        watch: bool,
        /// Polls per second with --watch
        #[arg(long, default_value_t = 10.0)]
        rate: f64,
        /// Stop after this many polls with --watch (0: until interrupted)
        #[arg(short = 'n', long, default_value_t = 0)]
        count: u64,
    },
    /// Send any SMP command and print the response as JSON (debugging)
    #[command(hide = true)]
    Raw {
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
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.verbose);

    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn init_logging(verbose: u8) {
    let filter = match verbose {
        0 => "warn",
        1 => "warn,aurora_link=debug,mcumgr_toolkit=info",
        _ => "warn,aurora_link=trace,mcumgr_toolkit=debug",
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| filter.into()),
        )
        .with_writer(std::io::stderr)
        .init();
}

fn run(cli: &Cli) -> Result<()> {
    match &cli.command {
        Command::Ports { all } => ports(cli, *all),
        Command::Ping { size, count } => ping(&connect(cli)?, cli, *size, *count),
        Command::Status => status(&connect(cli)?, cli),
        Command::Sensors { watch, rate, count } => {
            let link = connect(cli)?;
            if *watch {
                watch_sensors(&link, cli, *rate, *count)
            } else {
                let s = link.sensors()?;
                if cli.json {
                    println!("{}", serde_json::to_string(&s)?);
                } else {
                    print_sensors(&s);
                }
                Ok(())
            }
        }
        Command::Raw {
            group,
            id,
            write,
            payload,
        } => {
            let json: serde_json::Value =
                serde_json::from_str(payload).context("--payload is not JSON")?;
            let payload = aurora_link::ciborium::Value::serialized(&json).context("--payload")?;
            let cmd = aurora_link::aurora::RawCmd {
                write: *write,
                group: *group,
                id: *id,
                payload,
            };
            let rsp = connect(cli)?.raw(&cmd)?;
            println!("{}", serde_json::to_string_pretty(&rsp)?);
            Ok(())
        }
    }
}

fn connect(cli: &Cli) -> Result<Link> {
    let path = match &cli.port {
        Some(p) => p.clone(),
        None => pick_port()?,
    };
    let opts = LinkOptions {
        timeout: Duration::from_millis(cli.timeout),
        retries: cli.retries,
        line_gap: Duration::from_millis(cli.line_gap),
        ..LinkOptions::default()
    };
    Ok(Link::open(&path, &opts)?)
}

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

fn ports(cli: &Cli, all: bool) -> Result<()> {
    let ports: Vec<PortInfo> = aurora_link::list_ports()
        .into_iter()
        .filter(|p| all || p.usb_id.is_some())
        .collect();
    if cli.json {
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

fn ping(link: &Link, cli: &Cli, size: usize, count: u32) -> Result<()> {
    let mut rtts = Vec::new();
    for i in 0..count {
        let rtt = link
            .ping(size)
            .with_context(|| format!("echo {} of {count}", i + 1))?;
        rtts.push(rtt);
        if cli.json {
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
    if !cli.json && !rtts.is_empty() {
        let ms: Vec<f64> = rtts.iter().map(|d| d.as_secs_f64() * 1e3).collect();
        let min = ms.iter().copied().fold(f64::INFINITY, f64::min);
        let max = ms.iter().copied().fold(0.0, f64::max);
        let avg = ms.iter().sum::<f64>() / ms.len() as f64;
        println!("{count} echoes: min {min:.1} / avg {avg:.1} / max {max:.1} ms");
    }
    Ok(())
}

fn status(link: &Link, cli: &Cli) -> Result<()> {
    let state = link.state().context("aurora state")?;
    let uptime_ms = link.sensors().map(|s| s.uptime_ms).ok();
    let images = match link.images() {
        Ok(i) => Some(i),
        Err(LinkError::Device(aurora_link::DeviceErr::Mgmt(8))) => None,
        Err(e) => return Err(e).context("image list"),
    };

    if cli.json {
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

fn describe_state(s: &State) -> String {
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

fn age(ms: impl std::fmt::Display) -> String {
    format!("({ms} ms old)")
}

fn watch_sensors(link: &Link, cli: &Cli, rate: f64, count: u64) -> Result<()> {
    if !(rate > 0.0 && rate <= 200.0) {
        bail!("--rate must be between 0 and 200");
    }
    let period = Duration::from_secs_f64(1.0 / rate);
    let start = Instant::now();
    let mut next = start;
    let mut polls = 0u64;
    let mut errors = 0u64;
    let mut rtt_sum = Duration::ZERO;

    if !cli.json {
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
                if cli.json {
                    println!("{}", serde_json::to_string(&s)?);
                } else {
                    print_row(&s);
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

fn print_row(s: &Sensors) {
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

fn opt(v: Option<f64>, decimals: usize) -> String {
    v.map(|x| format!("{x:.decimals$}"))
        .unwrap_or_else(|| "-".into())
}

fn hms(ms: i64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x: &u8| format!("{x:02x}")).collect()
}
