//! A table as an Excel workbook (`.xlsx`): one sheet, the header row bold and frozen, numbers
//! as numbers and everything else as text. Notion databases are imported this way, so they
//! open in a spreadsheet program.

use std::io::Write;

use zip::write::SimpleFileOptions;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
/// Longest text a cell holds.
const MAX_CELL: usize = 32_767;

/// The workbook's bytes: `header` then `rows`, on a sheet named `sheet`.
pub fn write(sheet: &str, header: &[String], rows: &[Vec<String>]) -> Vec<u8> {
    let cols = std::iter::once(header).chain(rows.iter().map(Vec::as_slice)).map(<[String]>::len).max().unwrap_or(0);
    let mut data = String::new();
    for (r, row) in std::iter::once(header).chain(rows.iter().map(Vec::as_slice)).enumerate() {
        data.push_str(&format!("<row r=\"{}\">", r + 1));
        for (c, value) in row.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
            let at = format!("{}{}", column(c), r + 1);
            if r > 0 && is_number(value) {
                data.push_str(&format!("<c r=\"{at}\"><v>{value}</v></c>"));
            } else {
                let style = if r == 0 { " s=\"1\"" } else { "" };
                data.push_str(&format!("<c r=\"{at}\" t=\"inlineStr\"{style}><is><t xml:space=\"preserve\">{}</t></is></c>", escape(value)));
            }
        }
        data.push_str("</row>");
    }
    // Columns about as wide as their text, within reason.
    let widths: String = (0..cols)
        .map(|c| {
            let longest = std::iter::once(header).chain(rows.iter().map(Vec::as_slice)).filter_map(|r| r.get(c)).map(|v| v.lines().map(|l| l.chars().count()).max().unwrap_or(0)).max().unwrap_or(0);
            format!("<col min=\"{n}\" max=\"{n}\" width=\"{}\" customWidth=\"1\"/>", (longest + 2).clamp(8, 60), n = c + 1)
        })
        .collect();
    let cols_xml = if widths.is_empty() { String::new() } else { format!("<cols>{widths}</cols>") };
    let worksheet = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"{MAIN}\" xmlns:r=\"{REL}\"><sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>{cols_xml}<sheetData>{data}</sheetData></worksheet>"
    );
    let parts = [
        (
            "[Content_Types].xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/></Types>".to_owned(),
        ),
        ("_rels/.rels", format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"{PKG_REL}\"><Relationship Id=\"rId1\" Type=\"{REL}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>")),
        (
            "xl/workbook.xml",
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<workbook xmlns=\"{MAIN}\" xmlns:r=\"{REL}\"><sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>", escape(&sheet_name(sheet))),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"{PKG_REL}\"><Relationship Id=\"rId1\" Type=\"{REL}/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"{REL}/styles\" Target=\"styles.xml\"/></Relationships>"),
        ),
        (
            "xl/styles.xml",
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"{MAIN}\"><fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>"),
        ),
        ("xl/worksheets/sheet1.xml", worksheet),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, xml) in parts {
        // Writing to memory doesn't fail.
        let _ = zip.start_file(name, SimpleFileOptions::default()).and_then(|()| Ok(zip.write_all(xml.as_bytes())?));
    }
    zip.finish().map(|c| c.into_inner()).unwrap_or_default()
}

/// `A`, `B`, … `Z`, `AA`, … for a column from 0.
fn column(mut c: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// A number a spreadsheet can hold exactly as written (not `007`, `1e5` or a long id).
fn is_number(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    !int.is_empty()
        && int.bytes().all(|b| b.is_ascii_digit())
        && frac.bytes().all(|b| b.is_ascii_digit())
        && (int == "0" || !int.starts_with('0'))
        && !(digits.contains('.') && frac.is_empty())
        && int.len() + frac.len() <= 15
}

/// A sheet name Excel accepts: no `[]:*?/\`, at most 31 characters, not empty.
fn sheet_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect();
    let clean = clean.trim().trim_matches('\'').to_owned();
    if clean.is_empty() { "Sheet1".to_owned() } else { clean }
}

/// Text for XML: escaped, without the control characters XML can't hold, at most a cell long.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r')).take(MAX_CELL) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn part(book: &[u8], name: &str) -> String {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
        let mut s = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn a_table_as_a_workbook() {
        let header = vec!["Name".to_owned(), "Price".into(), "Code".into()];
        let rows = vec![vec!["Tea & <cake>".to_owned(), "4.50".into(), "007".into()], vec!["Bread".to_owned(), "-3".into(), String::new()]];
        let book = write("Shop: 2026/10", &header, &rows);
        let sheet = part(&book, "xl/worksheets/sheet1.xml");
        assert!(sheet.contains(r#"<c r="A1" t="inlineStr" s="1"><is><t xml:space="preserve">Name</t></is></c>"#), "{sheet}");
        assert!(sheet.contains(r#"<c r="A2" t="inlineStr"><is><t xml:space="preserve">Tea &amp; &lt;cake&gt;</t></is></c>"#));
        assert!(sheet.contains(r#"<c r="B2"><v>4.50</v></c>"#) && sheet.contains(r#"<c r="B3"><v>-3</v></c>"#), "numbers stay numbers");
        assert!(sheet.contains(r#"<c r="C2" t="inlineStr"><is><t xml:space="preserve">007</t></is></c>"#), "codes stay text");
        assert!(!sheet.contains(r#"r="C3""#), "empty cells are left out");
        assert!(sheet.contains(r#"state="frozen""#));
        assert!(part(&book, "xl/workbook.xml").contains(r#"<sheet name="Shop 202610""#));
        for name in ["[Content_Types].xml", "_rels/.rels", "xl/_rels/workbook.xml.rels", "xl/styles.xml"] {
            assert!(part(&book, name).starts_with("<?xml"));
        }
    }

    #[test]
    fn columns_numbers_and_names() {
        assert_eq!([0, 25, 26, 27, 51, 52, 701, 702].map(column), ["A", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA"]);
        for yes in ["0", "12", "-7", "3.25", "0.5"] {
            assert!(is_number(yes), "{yes}");
        }
        for no in ["", "-", "007", "1.", ".5", "1e5", "1,000", "12345678901234567", "4 kg", "1.2.3"] {
            assert!(!is_number(no), "{no}");
        }
        assert_eq!(sheet_name("  "), "Sheet1");
        assert_eq!(sheet_name(&"x".repeat(40)).len(), 31);
        assert_eq!(escape("a\u{1}b\"c"), "ab&quot;c");
    }
}
