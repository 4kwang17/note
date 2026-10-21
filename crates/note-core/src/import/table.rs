//! CSV and TSV files (spreadsheets, Notion databases) as tables.

/// Rows beyond this are left out of a table (the editor shows every cell).
pub const MAX_ROWS: usize = 1000;
pub const MAX_COLUMNS: usize = 50;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CsvTable {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Rows left out past [`MAX_ROWS`].
    pub dropped_rows: usize,
}

/// The delimiter of the first line: tab, semicolon (European Excel) or comma.
fn sniff(text: &str) -> u8 {
    let first = text.lines().next().unwrap_or("");
    let mut counts = [0usize; 3];
    let mut quoted = false;
    for c in first.chars() {
        match c {
            '"' => quoted = !quoted,
            '\t' if !quoted => counts[0] += 1,
            ';' if !quoted => counts[1] += 1,
            ',' if !quoted => counts[2] += 1,
            _ => {}
        }
    }
    let best = (0..3).max_by_key(|i| (counts[*i], *i)).unwrap_or(2);
    if counts[best] == 0 { b',' } else { b"\t;,"[best] }
}

/// Reads a CSV (or TSV) file; `None` when it has no rows at all.
pub fn read_csv(text: &str, tab: bool) -> Option<CsvTable> {
    read_csv_upto(text, tab, MAX_ROWS)
}

/// Like [`read_csv`], keeping every row (for a spreadsheet file rather than a table).
pub fn read_csv_all(text: &str, tab: bool) -> Option<CsvTable> {
    read_csv_upto(text, tab, usize::MAX)
}

fn read_csv_upto(text: &str, tab: bool, max_rows: usize) -> Option<CsvTable> {
    let delimiter = if tab { b'\t' } else { sniff(text) };
    let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(delimiter).from_reader(text.as_bytes());
    let mut table = CsvTable::default();
    let mut first = true;
    for record in reader.records() {
        let Ok(record) = record else { continue };
        let row: Vec<String> = record.iter().take(MAX_COLUMNS).map(|c| c.trim().to_owned()).collect();
        if first {
            table.header = row;
            first = false;
        } else if table.rows.len() >= max_rows {
            table.dropped_rows += 1;
        } else if !row.iter().all(String::is_empty) {
            table.rows.push(row);
        }
    }
    if first {
        return None;
    }
    let cols = std::iter::once(&table.header).chain(&table.rows).map(Vec::len).max().unwrap_or(1).max(1);
    table.header.resize(cols, String::new());
    for r in &mut table.rows {
        r.resize(cols, String::new());
    }
    Some(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quotes_delimiters_and_ragged_rows() {
        let t = read_csv("Name,Notes,Tags\n\"Smith, Ann\",\"said \"\"hi\"\"\nthen left\",a\nBob\n\n", false).unwrap();
        assert_eq!(t.header, ["Name", "Notes", "Tags"]);
        assert_eq!(t.rows, vec![vec!["Smith, Ann".to_owned(), "said \"hi\"\nthen left".into(), "a".into()], vec!["Bob".into(), String::new(), String::new()]]);
        let t = read_csv("a;b\n1;2\n", false).unwrap();
        assert_eq!(t.rows, vec![vec!["1".to_owned(), "2".into()]]);
        let t = read_csv("a\tb,c\n1\t2,3\n", true).unwrap();
        assert_eq!(t.header, ["a", "b,c"]);
        assert!(read_csv("", false).is_none());
    }

    #[test]
    fn caps_rows() {
        let text: String = std::iter::once("n\n".to_owned()).chain((0..MAX_ROWS + 5).map(|i| format!("{i}\n"))).collect();
        let t = read_csv(&text, false).unwrap();
        assert_eq!(t.rows.len(), MAX_ROWS);
        assert_eq!(t.dropped_rows, 5);
    }
}
