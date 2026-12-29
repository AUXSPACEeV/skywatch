//! Text formatting shared by the commands.

/// A number with `decimals` places, or "-" for none.
pub fn opt(v: Option<f64>, decimals: usize) -> String {
    v.map(|x| format!("{x:.decimals$}"))
        .unwrap_or_else(|| "-".into())
}

/// Milliseconds as hh:mm:ss.
pub fn hms(ms: i64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Bytes as lowercase hex.
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x: &u8| format!("{x:02x}")).collect()
}

/// "(N ms old)", for the age of a sample.
pub fn age(ms: impl std::fmt::Display) -> String {
    format!("({ms} ms old)")
}

/// How a table column lines up its cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// For text.
    Left,
    /// For numbers.
    Right,
}

/// A text table whose columns are as wide as their widest cell.
pub struct Table {
    columns: Vec<(String, Align)>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// A table with these column headers.
    pub fn new(columns: &[(&str, Align)]) -> Self {
        Self {
            columns: columns
                .iter()
                .map(|(name, align)| (name.to_string(), *align))
                .collect(),
            rows: Vec::new(),
        }
    }

    /// Adds a row; missing cells stay empty.
    pub fn row(&mut self, cells: Vec<String>) {
        self.rows.push(cells);
    }

    /// Prints the header and every row.
    pub fn print(&self) {
        let widths: Vec<usize> = (0..self.columns.len())
            .map(|i| {
                let header = self.columns[i].0.chars().count();
                let widest_cell = self.rows.iter().map(|r| width(r.get(i))).max();
                header.max(widest_cell.unwrap_or(0))
            })
            .collect();

        let header: Vec<String> = self.columns.iter().map(|(name, _)| name.clone()).collect();
        self.print_line(&header, &widths);
        for row in &self.rows {
            self.print_line(row, &widths);
        }
    }

    fn print_line(&self, cells: &[String], widths: &[usize]) {
        let mut line = String::new();
        for (i, ((_, align), w)) in self.columns.iter().zip(widths).enumerate() {
            let cell = cells.get(i).map(String::as_str).unwrap_or("");
            // Pad by characters, not bytes: units like "m/s²" and "°C"
            let pad = " ".repeat(w - cell.chars().count());
            match align {
                Align::Left => line += &format!("{cell}{pad}  "),
                Align::Right => line += &format!("{pad}{cell}  "),
            }
        }
        println!("{}", line.trim_end());
    }
}

fn width(cell: Option<&String>) -> usize {
    cell.map(|c| c.chars().count()).unwrap_or(0)
}

/// A byte count for people, e.g. "512 B", "1.6 KiB" or "4.7 MiB".
pub fn bytes(n: u64) -> String {
    const KIB: f64 = 1024.0;
    let n_f = n as f64;
    if n < 1024 {
        format!("{n} B")
    } else if n_f < KIB * KIB {
        format!("{:.1} KiB", n_f / KIB)
    } else if n_f < KIB * KIB * KIB {
        format!("{:.1} MiB", n_f / (KIB * KIB))
    } else {
        format!("{:.1} GiB", n_f / (KIB * KIB * KIB))
    }
}

/// A duration for people, e.g. "36 ms", "4.4 s", "1:05 min" or "2:03:20 h".
pub fn duration(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s < 1 {
        format!("{} ms", d.as_millis())
    } else if s < 10 {
        format!("{:.1} s", d.as_secs_f64())
    } else if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{}:{:02} min", s / 60, s % 60)
    } else {
        format!("{}:{:02}:{:02} h", s / 3600, s / 60 % 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn bytes_pick_a_readable_unit() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1610), "1.6 KiB");
        assert_eq!(bytes(4_939_776), "4.7 MiB");
    }

    #[test]
    fn durations_get_coarser_as_they_grow() {
        assert_eq!(duration(Duration::from_millis(36)), "36 ms");
        assert_eq!(duration(Duration::from_millis(4420)), "4.4 s");
        assert_eq!(duration(Duration::from_secs(42)), "42 s");
        assert_eq!(duration(Duration::from_secs(65)), "1:05 min");
        assert_eq!(duration(Duration::from_secs(7400)), "2:03:20 h");
    }
}
