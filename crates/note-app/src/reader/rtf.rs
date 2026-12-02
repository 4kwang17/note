//! RTF files: their text, paragraph by paragraph, with bold, italic, underline and
//! strike-through, headings by their style names, and indents. Fonts, colours, pictures, tables'
//! layout and fields' codes are left out; a table's cells come out as lines of text.

use std::collections::HashMap;

use encoding_rs::Encoding;

use super::{Doc, Part, Run};

/// Groups whose text isn't the document's.
const SKIPPED: &[&str] = &[
    "fonttbl", "colortbl", "stylesheet", "info", "pict", "header", "headerl", "headerr", "headerf", "footer", "footerl", "footerr", "footerf", "footnote", "fldinst", "listtable", "listoverridetable", "revtbl", "rsidtbl", "generator", "xmlnstbl", "themedata", "colorschememapping", "datastore", "latentstyles", "object", "objdata", "shp", "nonshppict", "bkmkstart", "bkmkend",
];

#[derive(Clone, Default)]
struct Group {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    skip: bool,
    /// Characters standing in for each `\u` character (`\ucN`).
    uc: usize,
}

struct Reader {
    doc: Doc,
    runs: Vec<Run>,
    /// Bytes of `\'hh` escapes waiting to be decoded together (one character may be two).
    bytes: Vec<u8>,
    encoding: &'static Encoding,
    /// Fallback characters after a `\u` still to drop.
    drop: usize,
    style: Option<i32>,
    styles: HashMap<i32, String>,
    indent: u8,
}

fn encoding_of(page: i32) -> &'static Encoding {
    match page {
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        10000 => encoding_rs::MACINTOSH,
        65001 => encoding_rs::UTF_8,
        n => Encoding::for_label(format!("windows-{n}").as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252),
    }
}

impl Reader {
    fn push(&mut self, text: &str, g: &Group) {
        if g.skip || text.is_empty() {
            return;
        }
        match self.runs.last_mut() {
            Some(r) if (r.bold, r.italic, r.underline, r.strike) == (g.bold, g.italic, g.underline, g.strike) => r.text.push_str(text),
            _ => self.runs.push(Run { text: text.to_owned(), bold: g.bold, italic: g.italic, underline: g.underline, strike: g.strike, code: false }),
        }
    }

    fn flush_bytes(&mut self, g: &Group) {
        if !self.bytes.is_empty() {
            let bytes = std::mem::take(&mut self.bytes);
            let text = self.encoding.decode_without_bom_handling(&bytes).0.into_owned();
            self.push(&text, g);
        }
    }

    fn paragraph(&mut self) {
        let runs = std::mem::take(&mut self.runs);
        let heading = self.style.and_then(|s| self.styles.get(&s)).and_then(|name| {
            let name = name.to_lowercase();
            if name == "title" { Some(1) } else { name.strip_prefix("heading ").and_then(|n| n.trim().parse::<u8>().ok()).map(|n| n.clamp(1, 4)) }
        });
        let empty = runs.iter().all(|r| r.text.trim().is_empty());
        match heading {
            Some(level) if !empty => self.doc.parts.push(Part::Heading(level, runs)),
            _ => {
                let spaced = match self.doc.parts.last() {
                    None => true,
                    Some(Part::Para { runs, .. }) => runs.is_empty(),
                    _ => false,
                };
                if !(empty && spaced) {
                    self.doc.parts.push(Part::Para { runs: if empty { Vec::new() } else { runs }, indent: self.indent, marker: None, quote: false });
                }
            }
        }
    }
}

/// Reads an RTF file's text.
pub fn read(data: &[u8]) -> Doc {
    let mut r = Reader { doc: Doc::default(), runs: Vec::new(), bytes: Vec::new(), encoding: encoding_rs::WINDOWS_1252, drop: 0, style: None, styles: HashMap::new(), indent: 0 };
    let mut stack: Vec<Group> = vec![Group { uc: 1, ..Default::default() }];
    // The style sheet's entries, read as they go by: `{\s1 … heading 1;}`.
    let mut sheet: Option<(usize, Option<i32>, String)> = None;
    let mut i = 0;
    // A group's first word decides whether it's skipped (`{\*\x …}` always is).
    let mut group_start = false;
    while i < data.len() {
        let c = data[i];
        let g = stack.last().cloned().unwrap_or_default();
        match c {
            b'{' => {
                r.flush_bytes(&g);
                stack.push(g);
                group_start = true;
                i += 1;
            }
            b'}' => {
                r.flush_bytes(&g);
                if let Some((depth, Some(n), name)) = &sheet
                    && stack.len() == depth + 1
                {
                    r.styles.insert(*n, name.trim().trim_end_matches(';').to_owned());
                }
                if sheet.as_ref().is_some_and(|(depth, ..)| stack.len() == depth + 1) {
                    sheet = sheet.map(|(d, _, _)| (d, None, String::new()));
                }
                if sheet.as_ref().is_some_and(|(depth, ..)| stack.len() == *depth) {
                    sheet = None;
                }
                if stack.len() > 1 {
                    stack.pop();
                }
                group_start = false;
                i += 1;
            }
            b'\\' => {
                let start = i + 1;
                let Some(&next) = data.get(start) else { break };
                if next.is_ascii_alphabetic() {
                    let mut j = start;
                    while j < data.len() && data[j].is_ascii_alphabetic() {
                        j += 1;
                    }
                    let word = std::str::from_utf8(&data[start..j]).unwrap_or_default().to_owned();
                    let num_start = j;
                    if j < data.len() && data[j] == b'-' {
                        j += 1;
                    }
                    while j < data.len() && data[j].is_ascii_digit() {
                        j += 1;
                    }
                    let param: Option<i32> = std::str::from_utf8(&data[num_start..j]).ok().and_then(|s| s.parse().ok());
                    if j < data.len() && data[j] == b' ' {
                        j += 1;
                    }
                    i = j;
                    if word != "u" {
                        r.flush_bytes(&g);
                    }
                    let first = std::mem::take(&mut group_start);
                    let top = stack.last_mut().expect("a group");
                    if first && SKIPPED.contains(&word.as_str()) {
                        if word == "stylesheet" {
                            sheet = Some((stack.len(), None, String::new()));
                        }
                        stack.last_mut().expect("a group").skip = true;
                        continue;
                    }
                    let flag = param != Some(0);
                    match word.as_str() {
                        "ansicpg" => r.encoding = encoding_of(param.unwrap_or(1252)),
                        "b" => top.bold = flag,
                        "i" => top.italic = flag,
                        "ul" | "uld" | "uldb" | "ulw" => top.underline = flag,
                        "ulnone" => top.underline = false,
                        "strike" | "striked" => top.strike = flag,
                        "plain" => (top.bold, top.italic, top.underline, top.strike) = (false, false, false, false),
                        "uc" => top.uc = param.unwrap_or(1).max(0) as usize,
                        "u" => {
                            r.flush_bytes(&g);
                            let n = param.unwrap_or(0);
                            let n = if n < 0 { n + 65536 } else { n } as u32;
                            if let Some(ch) = char::from_u32(n) {
                                r.push(&ch.to_string(), &g);
                            }
                            r.drop = g.uc;
                        }
                        "par" | "sect" | "page" => {
                            if !g.skip {
                                r.paragraph();
                            }
                        }
                        "row" | "cell" if !g.skip => {
                            if word == "row" {
                                r.paragraph();
                            } else {
                                r.push("\t", &g);
                            }
                        }
                        "line" => r.push("\n", &g),
                        "tab" => r.push("\t", &g),
                        "emdash" => r.push("—", &g),
                        "endash" => r.push("–", &g),
                        "bullet" => r.push("•", &g),
                        "lquote" => r.push("‘", &g),
                        "rquote" => r.push("’", &g),
                        "ldblquote" => r.push("“", &g),
                        "rdblquote" => r.push("”", &g),
                        "pard" => {
                            r.style = None;
                            r.indent = 0;
                        }
                        "s" => {
                            if let Some((depth, n, _)) = &mut sheet
                                && stack.len() == *depth + 1
                            {
                                *n = param;
                            } else if !g.skip {
                                r.style = param;
                            }
                        }
                        "li" => r.indent = (param.unwrap_or(0) / 720).clamp(0, 6) as u8,
                        _ => {}
                    }
                    continue;
                }
                i = start + 1;
                match next {
                    b'\'' => {
                        let hex = data.get(start + 1..start + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                        i = start + 3;
                        if let Some(b) = hex {
                            if r.drop > 0 {
                                r.drop -= 1;
                            } else if !g.skip {
                                r.bytes.push(b);
                            }
                        }
                    }
                    b'*' => {
                        if group_start {
                            stack.last_mut().expect("a group").skip = true;
                        }
                    }
                    b'~' => r.push("\u{a0}", &g),
                    b'_' => r.push("-", &g),
                    b'\n' | b'\r' => {
                        if !g.skip {
                            r.flush_bytes(&g);
                            r.paragraph();
                        }
                    }
                    b'-' => {}
                    other => {
                        r.flush_bytes(&g);
                        r.push(&(other as char).to_string(), &g);
                    }
                }
                group_start = false;
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                // Plain text, up to the next control character.
                let mut j = i;
                while j < data.len() && !matches!(data[j], b'{' | b'}' | b'\\' | b'\r' | b'\n') {
                    j += 1;
                }
                let mut chunk = &data[i..j];
                while r.drop > 0 && !chunk.is_empty() {
                    chunk = &chunk[1..];
                    r.drop -= 1;
                }
                if let Some((depth, _, name)) = &mut sheet
                    && stack.len() == *depth + 1
                {
                    name.push_str(&String::from_utf8_lossy(chunk));
                } else if !g.skip {
                    r.bytes.extend_from_slice(chunk);
                }
                group_start = false;
                i = j;
            }
        }
    }
    let g = stack.last().cloned().unwrap_or_default();
    r.flush_bytes(&g);
    if r.runs.iter().any(|run| !run.text.trim().is_empty()) {
        r.paragraph();
    }
    while matches!(r.doc.parts.last(), Some(Part::Para { runs, .. }) if runs.is_empty()) {
        r.doc.parts.pop();
    }
    r.doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_with_styles_headings_and_escapes() {
        let rtf = br"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Times;}}{\colortbl;\red0\green0\blue0;}
{\stylesheet{\s0 Normal;}{\s1\b heading 1;}}
{\*\generator Some app;}
\pard\s1 Plan\par
\pard Hello {\b bold} and {\i italic\i0  plain}, caf\'e9 U+8212? done.\par
\par\par
\pard\li720 Indented\line second line\par
{\header Page header}
}";
        // `U+` stands for the backslash-u control word, spelled out here so it stays as it is.
        let rtf = String::from_utf8_lossy(rtf).replace("U+", "\\u");
        let doc = read(rtf.as_bytes());
        assert_eq!(doc.parts[0], Part::Heading(1, vec![Run::plain("Plan")]));
        let Part::Para { runs, .. } = &doc.parts[1] else { panic!("{:?}", doc.parts) };
        assert_eq!(super::super::plain(runs), "Hello bold and italic plain, café — done.");
        assert!(runs.iter().any(|r| r.bold && r.text == "bold"));
        assert!(runs.iter().any(|r| r.italic && r.text == "italic"));
        assert_eq!(doc.parts[2], Part::Para { runs: vec![], indent: 0, marker: None, quote: false }, "empty paragraphs become one space");
        assert!(matches!(&doc.parts[3], Part::Para { indent: 1, runs, .. } if super::super::plain(runs) == "Indented\nsecond line"));
        assert_eq!(doc.parts.len(), 4, "{:?}", doc.parts);
        assert!(!doc.text().contains("Times") && !doc.text().contains("Some app") && !doc.text().contains("header"));
    }

    #[test]
    fn korean_in_its_code_page_and_as_unicode() {
        let mut rtf = br"{\rtf1\ansi\ansicpg949 ".to_vec();
        for b in encoding_rs::EUC_KR.encode("한글").0.iter() {
            rtf.extend_from_slice(format!("\\'{b:02x}").as_bytes());
        }
        rtf.extend_from_slice(" \\uc2 U+54620\\'c7\\'d1!}".replace("U+", "\\u").as_bytes());
        let doc = read(&rtf);
        assert_eq!(doc.text(), "한글 한!");
    }
}
