//! Material Symbols by name, for page icons stored as `ms:<name>`. The names and code points
//! are in `assets/material-symbols.txt` (from `egui_material_icons`), sorted by name.

use std::sync::OnceLock;

/// `(name, glyph)`, sorted by name.
pub fn symbols() -> &'static [(&'static str, String)] {
    static SYMBOLS: OnceLock<Vec<(&'static str, String)>> = OnceLock::new();
    SYMBOLS.get_or_init(|| {
        include_str!("../../assets/material-symbols.txt")
            .lines()
            .filter_map(|line| {
                let (name, code) = line.split_once(' ')?;
                Some((name, char::from_u32(u32::from_str_radix(code, 16).ok()?)?.to_string()))
            })
            .collect()
    })
}

/// The glyph of a symbol name.
pub fn symbol(name: &str) -> Option<&'static str> {
    let all = symbols();
    all.binary_search_by(|(n, _)| (*n).cmp(name)).ok().map(|i| all[i].1.as_str())
}

/// Symbols whose name contains the query (prefix matches first).
pub fn search(query: &str) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_lowercase().replace([' ', '-'], "_");
    let hits = symbols().iter().map(|(n, g)| (*n, g.as_str())).filter(|(n, _)| n.contains(&q));
    let (mut first, rest): (Vec<_>, Vec<_>) = hits.partition(|(n, _)| n.starts_with(&q));
    first.extend(rest);
    first
}

#[cfg(test)]
mod tests {
    #[test]
    fn lookup() {
        assert!(super::symbols().windows(2).all(|w| w[0].0 < w[1].0));
        assert!(super::symbol("description").is_some());
        assert!(super::symbol("not_an_icon").is_none());
        assert!(super::search("calendar")[0].0.starts_with("calendar"));
    }
}
