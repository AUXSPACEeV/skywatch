//! Text formatting shared by the commands.

/// A number with `decimals` places, or "-" for none
pub fn opt(v: Option<f64>, decimals: usize) -> String {
    v.map(|x| format!("{x:.decimals$}"))
        .unwrap_or_else(|| "-".into())
}

/// Milliseconds as hh:mm:ss
pub fn hms(ms: i64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Bytes as lowercase hex
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x: &u8| format!("{x:02x}")).collect()
}

/// "(N ms old)", for the age of a sample
pub fn age(ms: impl std::fmt::Display) -> String {
    format!("({ms} ms old)")
}

/// How a table column lines up its cells
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// Text
    Left,
    /// Numbers
    Right,
}

/// A text table whose columns are as wide as their widest cell
pub struct Table {
    columns: Vec<(String, Align)>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// A table with these column headers
    pub fn new(columns: &[(&str, Align)]) -> Self {
        Self {
            columns: columns
                .iter()
                .map(|(name, align)| (name.to_string(), *align))
                .collect(),
            rows: Vec::new(),
        }
    }

    /// Adds a row; missing cells stay empty
    pub fn row(&mut self, cells: Vec<String>) {
        self.rows.push(cells);
    }

    /// Prints the header and every row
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
