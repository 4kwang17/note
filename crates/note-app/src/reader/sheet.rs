//! Spreadsheets (Excel and OpenDocument, by calamine) and CSV files, as sheets of cell text.
//! Values only: formulas show their last result, and formatting, charts and pictures are left out.

use std::io::Cursor;

use calamine::{Data, Reader};

/// Most rows and columns of a sheet shown (every column of a row is laid out, so fewer of those).
pub const MAX_ROWS: usize = 200_000;
pub const MAX_COLUMNS: usize = 200;

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    /// Where the first row and column are (a sheet may start lower or further right than A1).
    pub origin: (usize, usize),
    pub columns: usize,
    /// Rows or columns past the limits were left out.
    pub cut: bool,
}

pub struct Book {
    pub sheets: Vec<Sheet>,
}

/// A cell's value as shown: whole numbers without decimals, dates as dates.
fn cell_text(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Int(n) => n.to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                let s = format!("{f:.10}");
                s.trim_end_matches('0').trim_end_matches('.').to_owned()
            }
        }
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        Data::DateTime(d) => match d.as_datetime() {
            Some(t) if t.time() == chrono::NaiveTime::MIN => t.format("%Y-%m-%d").to_string(),
            Some(t) if t.date() == chrono::NaiveDate::from_ymd_opt(1899, 12, 31).unwrap_or_default() || t.date() == chrono::NaiveDate::from_ymd_opt(1899, 12, 30).unwrap_or_default() => t.format("%H:%M:%S").to_string(),
            Some(t) => t.format("%Y-%m-%d %H:%M").to_string(),
            None => d.to_string(),
        },
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("{e}"),
    }
}

/// An Excel (`.xlsx`, `.xlsm`, `.xlsb`, `.xls`) or OpenDocument (`.ods`) workbook.
pub fn read_workbook(data: Vec<u8>) -> Result<Book, String> {
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(data)).map_err(|e| format!("Notes couldn't read this spreadsheet: {e}"))?;
    let mut sheets = Vec::new();
    for name in book.sheet_names() {
        let range = match book.worksheet_range(&name) {
            Ok(r) => r,
            // A chart sheet, say: shown empty.
            Err(_) => calamine::Range::empty(),
        };
        let (start_row, start_col) = range.start().map_or((0, 0), |(r, c)| (r as usize, c as usize));
        let columns = range.width().min(MAX_COLUMNS);
        let cut = range.height() > MAX_ROWS || range.width() > MAX_COLUMNS;
        let rows: Vec<Vec<String>> = range.rows().take(MAX_ROWS).map(|row| row.iter().take(MAX_COLUMNS).map(cell_text).collect()).collect();
        sheets.push(Sheet { name, rows, origin: (start_row, start_col), columns, cut });
    }
    if sheets.is_empty() {
        return Err("This spreadsheet has no sheets.".into());
    }
    Ok(Book { sheets })
}

/// A CSV or TSV file's text: commas, semicolons or tabs, whichever its first line has most of.
pub fn read_csv(text: &str, name: &str, cut: bool) -> Book {
    let first = text.lines().next().unwrap_or_default();
    let delimiter = if name.to_lowercase().ends_with(".tsv") {
        b'\t'
    } else {
        b",;\t".iter().copied().max_by_key(|d| first.bytes().filter(|b| b == d).count()).filter(|d| first.as_bytes().contains(d)).unwrap_or(b',')
    };
    let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(delimiter).from_reader(text.as_bytes());
    let mut rows = Vec::new();
    let mut cut = cut;
    for record in reader.records() {
        let Ok(record) = record else { continue };
        if rows.len() == MAX_ROWS {
            cut = true;
            break;
        }
        cut |= record.len() > MAX_COLUMNS;
        rows.push(record.iter().take(MAX_COLUMNS).map(str::to_owned).collect::<Vec<_>>());
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let stem = std::path::Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name).to_owned();
    Book { sheets: vec![Sheet { name: stem, rows, origin: (0, 0), columns, cut }] }
}

/// A column's letters: A, B, … Z, AA, AB…
pub fn column_name(mut n: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workbook_reads_with_numbers_as_numbers() {
        let book = read_workbook(super::super::samples::xlsx()).unwrap();
        let sheet = &book.sheets[0];
        assert_eq!(sheet.name, "Shopping");
        assert_eq!(sheet.rows[0], vec!["Item", "Qty", "Price"]);
        assert_eq!(sheet.rows[2], vec!["Pears", "12", "0.75"]);
        assert_eq!(sheet.rows[3], vec!["감", "7", "2"]);
        assert_eq!((sheet.columns, sheet.origin, sheet.cut), (3, (0, 0), false));
        assert!(read_workbook(b"not a workbook".to_vec()).is_err());
    }

    #[test]
    fn csv_by_its_delimiter_with_quotes_and_ragged_rows() {
        let book = read_csv("name;city\nKim;\"Seoul; Mapo\"\nLee\n", "people.csv", false);
        assert_eq!(book.sheets[0].rows, vec![vec!["name", "city"], vec!["Kim", "Seoul; Mapo"], vec!["Lee"]]);
        assert_eq!((book.sheets[0].columns, book.sheets[0].name.as_str()), (2, "people"));
        let tsv = read_csv("a,b\tc\n", "x.tsv", false);
        assert_eq!(tsv.sheets[0].rows, vec![vec!["a,b", "c"]]);
        assert_eq!(read_csv("", "empty.csv", false).sheets[0].rows.len(), 0);
    }

    #[test]
    fn values_and_columns_as_shown() {
        assert_eq!(cell_text(&Data::Float(3.0)), "3");
        assert_eq!(cell_text(&Data::Float(0.1 + 0.2)), "0.3");
        assert_eq!(cell_text(&Data::Bool(true)), "TRUE");
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
    }
}
