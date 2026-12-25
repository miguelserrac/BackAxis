//! Import of user CSV files with a date column and OHLC(V) columns.

use backaxis_engine::calendar::DAY;
use backaxis_engine::frame::Frame;
use backaxis_engine::timeframe::TIMEFRAMES;
use backaxis_engine::{num, tr, Error, Result};
use chrono::{DateTime, NaiveDate, NaiveDateTime};

use super::{clean, Repairs};

const DATE_COLUMNS: [&str; 6] = ["date", "datetime", "timestamp", "time", "open time", "open_time"];

/// Cells that mean "no value".
const MISSING: [&str; 19] = [
    "", "#N/A", "#N/A N/A", "#NA", "-1.#IND", "-1.#QNAN", "-NaN", "-nan", "1.#IND", "1.#QNAN", "<NA>", "N/A", "NA",
    "NULL", "NaN", "None", "n/a", "nan", "null",
];

const DATE_FORMATS: [&str; 23] = [
    "%Y%m%d",
    "%Y-%m-%d",
    "%Y/%m/%d",
    "%Y.%m.%d",
    "%m/%d/%y",
    "%d/%m/%y",
    "%m/%d/%Y",
    "%d/%m/%Y",
    "%m-%d-%Y",
    "%d-%m-%Y",
    "%m.%d.%Y",
    "%d.%m.%Y",
    "%b %d, %Y",
    "%B %d, %Y",
    "%b %d %Y",
    "%B %d %Y",
    "%d-%b-%Y",
    "%d-%B-%Y",
    "%d-%b-%y",
    "%d %b %Y",
    "%d %B %Y",
    "%d %b, %Y",
    "%a %b %d %Y",
];

const TIME_FORMATS: [&str; 6] = ["", "%H:%M", "%H:%M:%S", "%H:%M:%S%.f", "%I:%M %p", "%I:%M:%S %p"];

/// One way of writing dates: date format, separator, time format and whether it has an offset.
#[derive(Clone, Copy)]
struct Format {
    date: &'static str,
    separator: &'static str,
    time: &'static str,
    offset: bool,
}

impl Format {
    /// UTC seconds of a text written this way; without an offset it is UTC.
    fn parse(&self, text: &str) -> Option<i64> {
        // chrono would read "01/02/24" as year 1.
        if self.date.starts_with("%Y") && !text.bytes().take(4).all(|b| b.is_ascii_digit()) {
            return None;
        }
        if self.time.is_empty() {
            let day = NaiveDate::parse_from_str(text, self.date).ok()?;
            return Some(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp());
        }
        let format = format!("{}{}{}", self.date, self.separator, self.time);
        if !self.offset {
            return NaiveDateTime::parse_from_str(text, &format).ok().map(|t| t.and_utc().timestamp());
        }
        let text = text.strip_suffix('Z').map_or_else(|| text.to_string(), |t| format!("{t}+00:00"));
        DateTime::parse_from_str(&text, &format!("{format}%z")).ok().map(|t| t.timestamp())
    }

    fn guess(text: &str) -> Option<Format> {
        for date in DATE_FORMATS {
            for time in TIME_FORMATS {
                for (separator, offset) in [(" ", false), ("T", false), (" ", true), ("T", true)] {
                    let format = Format { date, separator, time, offset };
                    if format.parse(text).is_some() {
                        return Some(format);
                    }
                }
            }
        }
        None
    }
}

/// Non-empty records with the number of the line where each one ends.
fn records(text: &str, separator: char) -> Vec<(usize, Vec<String>)> {
    let mut out = Vec::new();
    let (mut row, mut cell, mut quoted, mut line) = (Vec::new(), String::new(), false, 1);
    let mut chars = text.chars().peekable();
    let mut finish = |row: &mut Vec<String>, cell: &mut String, line: usize| {
        row.push(std::mem::take(cell));
        let row = std::mem::take(row);
        if row.len() > 1 || !row[0].trim().is_empty() {
            out.push((line, row));
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted || cell.trim().is_empty() => {
                if !quoted {
                    cell.clear();
                }
                quoted = !quoted;
            }
            '\r' if !quoted => {}
            '\n' => {
                if quoted {
                    cell.push(c);
                } else {
                    finish(&mut row, &mut cell, line);
                }
                line += 1;
            }
            c if c == separator && !quoted => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        finish(&mut row, &mut cell, line);
    }
    out
}

/// Date column in UTC seconds. All the dates must be written like the first one; the others are
/// left out. Numbers are Unix times in seconds or milliseconds, or dates like `20240102`.
fn dates(cells: &[&str]) -> Vec<Option<i64>> {
    let present = |c: &&str| !MISSING.contains(c);
    let numbers: Option<Vec<Option<f64>>> =
        cells.iter().map(|c| if present(c) { c.parse().ok().map(Some) } else { Some(None) }).collect();
    let compact =
        |c: &str| c.len() == 8 && c.bytes().all(|b| b.is_ascii_digit()) && (c.starts_with("19") || c.starts_with("20"));
    let has_dates = cells.iter().any(present) && cells.iter().filter(|c| present(c)).all(|c| compact(c));
    if let Some(numbers) = numbers.filter(|_| !has_dates) {
        let largest = numbers.iter().flatten().fold(0.0_f64, |m, x| m.max(x.abs()));
        let unit = if largest > 1e11 { 1000.0 } else { 1.0 };
        return numbers.into_iter().map(|x| x.filter(|x| x.is_finite()).map(|x| (x / unit).floor() as i64)).collect();
    }
    let format = cells.iter().copied().find(present).and_then(Format::guess);
    let parse = |c: &&str| match format {
        Some(f) => f.parse(c),
        None => Format::guess(c)?.parse(c),
    };
    cells.iter().map(parse).collect()
}

pub fn parse(text: &str) -> Result<(Frame, Repairs)> {
    let unreadable = |e: String| Error::data(tr!("Could not read CSV: {error}", error = e));
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let separator = [',', '\t', ';', '|', ' ', ':'].into_iter().find(|c| first.contains(*c));
    let separator = separator.ok_or_else(|| unreadable("Could not determine delimiter".into()))?;
    let mut rows = records(text, separator).into_iter();
    let header = rows.next().map(|r| r.1).unwrap_or_default();
    let mut rows: Vec<_> = rows.collect();
    // Separators at the end of the rows add empty cells.
    let extra = |r: &[String]| r.iter().skip(header.len()).all(|c| c.trim().is_empty());
    if rows.iter().all(|r| extra(&r.1)) {
        rows.iter_mut().for_each(|r| r.1.truncate(header.len()));
    }
    // Like pandas: when the rows are longer than the header, their first cells are an index.
    let shift = rows.first().map_or(0, |r| r.1.len().saturating_sub(header.len()));
    let width = header.len() + shift;
    if let Some((line, row)) = rows.iter().find(|r| r.1.len() > width) {
        return Err(unreadable(format!("Expected {width} fields in line {line}, saw {}", row.len())));
    }
    // The last of the columns with the same name counts.
    let find = |name: &str| header.iter().rposition(|h| h.to_lowercase().trim() == name).map(|i| i + shift);
    let date = DATE_COLUMNS
        .iter()
        .find_map(|n| find(n))
        .ok_or_else(|| Error::data(tr!("CSV must contain a date/datetime/timestamp column")))?;
    let names = ["open", "high", "low", "close"];
    let missing: Vec<&str> = names.into_iter().filter(|n| find(n).is_none()).collect();
    if !missing.is_empty() {
        return Err(Error::data(tr!("CSV is missing columns: {columns}", columns = missing.join(", "))));
    }
    let cell = |row: &'_ [String], i: usize| -> String { row.get(i).map_or("", |c| c.trim()).to_string() };
    let value = |row: &[String], name: &str| match find(name) {
        Some(i) => num::parse_py_float(&cell(row, i)).unwrap_or(f64::NAN),
        None => 0.0,
    };
    let texts: Vec<String> = rows.iter().map(|r| cell(&r.1, date)).collect();
    let times = dates(&texts.iter().map(String::as_str).collect::<Vec<_>>());
    let mut raw = Frame::with_capacity(rows.len());
    for ((_, row), t) in rows.iter().zip(times) {
        if let Some(t) = t {
            raw.push(t, ["open", "high", "low", "close", "volume"].map(|n| value(row, n)));
        }
    }
    let (df, repairs) = clean(&raw);
    if df.is_empty() {
        return Err(Error::data(tr!("CSV contains no valid rows")));
    }
    Ok((df, repairs))
}

/// Timeframe closest to the usual distance between bars.
pub fn infer_timeframe(df: &Frame) -> &'static str {
    if df.len() < 3 {
        return "1d";
    }
    let steps: Vec<f64> = df.ts.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
    let step = num::median(&steps);
    let distance = |seconds: i64| (seconds as f64 - step).abs();
    let mut best = ("1d", distance(DAY));
    for (name, seconds) in TIMEFRAMES {
        if distance(seconds) < best.1 {
            best = (name, distance(seconds));
        }
    }
    best.0
}
