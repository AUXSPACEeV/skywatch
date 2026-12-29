//! `thresholds`: show and change the flight thresholds of the state machine.
//!
//! Values are whole numbers in the unit each threshold names (m, m/s^2,
//! ms, deg, samples). A change is checked against the board's names and
//! limits before it is sent, shown as old → new, and written all at once.

use std::io::{BufRead, IsTerminal};

use anyhow::{Context, Result, bail};
use aurora_link::{
    FlightState, Link, LinkError, ThresholdField, ThresholdInfo, ThresholdValues, ThresholdsWrite,
};
use clap::Subcommand;

use crate::Global;
use crate::connect::connect;
use crate::format::{Align, Table};

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Show the running thresholds (the default)
    Show,
    /// Show units, limits, defaults and descriptions
    Info,
    /// Change thresholds, e.g. `set T_M=25 TO_A=20000`
    Set {
        /// NAME=VALUE, in the unit `thresholds info` shows. Names in any case
        #[arg(required = true, value_parser = parse_assignment)]
        changes: Vec<(String, i32)>,
        #[command(flatten)]
        write: WriteOpts,
    },
    /// Go back to the factory defaults
    Defaults {
        #[command(flatten)]
        write: WriteOpts,
    },
}

/// Options of the commands that write
#[derive(clap::Args)]
struct WriteOpts {
    /// Only until the next reboot: don't store the result in flash
    #[arg(long)]
    no_save: bool,
    /// Store in flash without asking
    #[arg(short, long)]
    yes: bool,
}

pub fn run(global: &Global, args: &Args) -> Result<()> {
    let link = connect(global)?;
    let info = link.threshold_info().context("reading threshold_info")?;

    match &args.action {
        None | Some(Action::Show) => show(&link, &info, global),
        Some(Action::Info) => show_info(&info, global),
        Some(Action::Set { changes, write }) => {
            let changes = info.check(changes.iter().map(|(name, v)| (name.as_str(), *v)))?;
            apply(
                &link,
                &info,
                ThresholdsWrite::change(changes),
                write,
                global,
            )
        }
        Some(Action::Defaults { write }) => apply(
            &link,
            &info,
            ThresholdsWrite::factory_defaults(),
            write,
            global,
        ),
    }
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// `thresholds` and `thresholds show`.
fn show(link: &Link, info: &ThresholdInfo, global: &Global) -> Result<()> {
    let running = link.thresholds().context("reading the thresholds")?;

    if global.json {
        /// A field of `threshold_info` with its running value.
        #[derive(serde::Serialize)]
        struct Row<'a> {
            #[serde(flatten)]
            field: &'a ThresholdField,
            value: Option<i32>,
        }
        let rows: Vec<Row> = info
            .fields
            .iter()
            .map(|field| Row {
                field,
                value: running.get(&field.name).copied(),
            })
            .collect();
        println!("{}", serde_json::json!({ "thresholds": rows }));
        return Ok(());
    }

    let mut table = Table::new(&[
        ("NAME", Align::Left),
        ("VALUE", Align::Right),
        ("UNIT", Align::Left),
        ("DEFAULT", Align::Right),
        ("", Align::Left),
        ("DESCRIPTION", Align::Left),
    ]);
    let mut any_changed = false;
    for field in &info.fields {
        let value = running.get(&field.name);
        let changed = value.is_some_and(|v| *v != field.default);
        any_changed |= changed;
        table.row(vec![
            field.name.clone(),
            value.map(i32::to_string).unwrap_or_else(|| "-".into()),
            field.unit.clone(),
            field.default.to_string(),
            if changed { "*" } else { "" }.into(),
            field.desc.clone(),
        ]);
    }
    table.print();
    if any_changed {
        println!("\n* differs from the factory default");
    }
    Ok(())
}

/// `thresholds info`.
fn show_info(info: &ThresholdInfo, global: &Global) -> Result<()> {
    if global.json {
        println!("{}", serde_json::to_string(info)?);
        return Ok(());
    }

    let mut table = Table::new(&[
        ("NAME", Align::Left),
        ("UNIT", Align::Left),
        ("MIN", Align::Right),
        ("MAX", Align::Right),
        ("DEFAULT", Align::Right),
        ("DESCRIPTION", Align::Left),
    ]);
    for field in &info.fields {
        table.row(vec![
            field.name.clone(),
            field.unit.clone(),
            field.min.to_string(),
            field.max.to_string(),
            field.default.to_string(),
            field.desc.clone(),
        ]);
    }
    table.print();
    Ok(())
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// One threshold that a write changes.
struct Change<'a> {
    field: &'a ThresholdField,
    old: Option<i32>,
    new: i32,
}

/// `thresholds set` and `thresholds defaults`: preview, confirm, write,
/// report.
fn apply(
    link: &Link,
    info: &ThresholdInfo,
    request: ThresholdsWrite,
    opts: &WriteOpts,
    global: &Global,
) -> Result<()> {
    let request = request.with_save(!opts.no_save);
    ensure_idle(link)?;

    let running = link.thresholds().context("reading the thresholds")?;
    let expected = request.predict(&running, info);
    let changes = changes(info, &running, &expected);

    if changes.is_empty() {
        report(global, &changes, None);
        return Ok(());
    }
    if !global.json {
        print_changes(&changes);
    }
    if request.save && !opts.yes {
        confirm("Store in flash?")?;
    }

    let written = link
        .write_thresholds(request)
        .map_err(explain_write_error)?;
    if written.values != expected {
        eprintln!("warning: the board reports other values than expected; check with `thresholds`");
    }
    report(global, &changes, Some(written.saved));
    Ok(())
}

/// Thresholds only change in IDLE. Asking first gives a clearer message
/// than the refused write, and before the confirmation question.
fn ensure_idle(link: &Link) -> Result<()> {
    let state = link.state().context("reading the flight state")?;
    if state.flight_state() != Some(FlightState::Idle) {
        bail!(
            "thresholds only change in IDLE; the board is in {}",
            state.state
        );
    }
    Ok(())
}

/// The thresholds whose value differs between `running` and `expected`,
/// in the board's order.
fn changes<'a>(
    info: &'a ThresholdInfo,
    running: &ThresholdValues,
    expected: &ThresholdValues,
) -> Vec<Change<'a>> {
    info.fields
        .iter()
        .filter_map(|field| {
            let old = running.get(&field.name).copied();
            let new = *expected.get(&field.name)?;
            (old != Some(new)).then_some(Change { field, old, new })
        })
        .collect()
}

fn print_changes(changes: &[Change]) {
    let mut table = Table::new(&[
        ("NAME", Align::Left),
        ("OLD", Align::Right),
        ("", Align::Left),
        ("NEW", Align::Right),
        ("UNIT", Align::Left),
    ]);
    for c in changes {
        table.row(vec![
            c.field.name.clone(),
            c.old.map(|v| v.to_string()).unwrap_or_else(|| "-".into()),
            "→".into(),
            c.new.to_string(),
            c.field.unit.clone(),
        ]);
    }
    table.print();
}

/// The outcome: nothing to do (`saved` is `None`), or written.
fn report(global: &Global, changes: &[Change], saved: Option<bool>) {
    if global.json {
        let changes: Vec<_> = changes
            .iter()
            .map(|c| serde_json::json!({"name": c.field.name, "old": c.old, "new": c.new}))
            .collect();
        println!(
            "{}",
            serde_json::json!({"changes": changes, "written": saved.is_some(), "saved": saved == Some(true)})
        );
        return;
    }
    match saved {
        None => println!("Nothing to change."),
        Some(true) => println!("Written and stored in flash."),
        Some(false) => println!("Written, not stored: lasts until the next reboot."),
    }
}

/// Asks a yes/no question on the terminal. Anything but yes cancels.
fn confirm(question: &str) -> Result<()> {
    if !std::io::stdin().is_terminal() {
        bail!("no terminal to ask \"{question}\" on; pass --yes to confirm");
    }
    eprint!("{question} [y/N] ");
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    match answer.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Ok(()),
        _ => bail!("cancelled, nothing written"),
    }
}

/// Adds what the error means for the thresholds.
fn explain_write_error(e: LinkError) -> anyhow::Error {
    use aurora_link::{AuroraErr, DeviceErr};
    let hint = match &e {
        _ if e.is_refused() => "refused: thresholds only change in IDLE",
        LinkError::Device(DeviceErr::Aurora(AuroraErr::StoreFailed)) => {
            "written, but storing in flash failed: the change lasts until the next reboot"
        }
        LinkError::Device(DeviceErr::Aurora(AuroraErr::FieldUnknown | AuroraErr::FieldRange)) => {
            "the board rejected a name or value that its threshold_info allows"
        }
        _ => "writing the thresholds",
    };
    anyhow::Error::new(e).context(hint)
}

/// Parses `NAME=VALUE`.
fn parse_assignment(s: &str) -> Result<(String, i32), String> {
    let (name, value) = s
        .split_once('=')
        .ok_or_else(|| format!("expected NAME=VALUE, got `{s}`"))?;
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("missing name in `{s}`"));
    }
    let value = value.trim().parse::<i32>().map_err(|_| {
        format!("{name}: `{value}` is not a whole number (values are in the unit `thresholds info` shows)")
    })?;
    Ok((name.to_owned(), value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str) -> ThresholdField {
        ThresholdField {
            name: name.into(),
            unit: "m".into(),
            desc: String::new(),
            min: 0,
            max: 1000,
            default: 0,
        }
    }

    fn values(pairs: &[(&str, i32)]) -> ThresholdValues {
        pairs.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    #[test]
    fn parses_assignments() {
        assert_eq!(parse_assignment("T_M=25"), Ok(("T_M".into(), 25)));
        assert_eq!(parse_assignment(" t_m = -3 "), Ok(("t_m".into(), -3)));
        assert!(parse_assignment("T_M").is_err());
        assert!(parse_assignment("=5").is_err());
        assert!(parse_assignment("T_M=2.5").is_err());
    }

    #[test]
    fn changes_keep_the_board_order_and_skip_equal_values() {
        let info = ThresholdInfo {
            fields: vec![field("T_M"), field("T_H"), field("TO_A")],
        };
        let running = values(&[("T_M", 200), ("T_H", 10), ("TO_A", 60)]);
        let expected = values(&[("T_M", 25), ("T_H", 10), ("TO_A", 20)]);

        let names: Vec<_> = changes(&info, &running, &expected)
            .iter()
            .map(|c| (c.field.name.as_str(), c.old, c.new))
            .collect();
        assert_eq!(names, [("T_M", Some(200), 25), ("TO_A", Some(60), 20)]);
    }
}
