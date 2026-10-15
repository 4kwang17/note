//! Links in exported Markdown: upload links (`(/api/assets/ID)`), sub-page blocks and
//! `[[page links]]` (the `notes-subpage:` / `notes-page:` placeholders written by
//! [`crate::doc::markdown`]) become relative links to files of the export.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::layout::{UNTITLED, relative_path};
use super::{ExportPage, is_js_space};
use crate::api::Id;
use crate::doc::markdown::{PAGE_LINK_PREFIX, SUBPAGE_LINK_PREFIX};
use crate::icons::{emoji_of, emoji_prefix};

const ASSET_PATH: &str = "/api/assets/";
/// Length of a UUID in text form.
const UUID_LEN: usize = 36;

fn starts_with_ignore_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// `8-4-4-4-12` hex digits, in either case.
fn is_uuid(s: &str) -> bool {
    s.len() == UUID_LEN
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

/// An upload link target starting at the `(` at `open`: `(/api/assets/{uuid})`, the path
/// optionally after an `http(s)://host` origin; letters match in any case. Returns the end
/// of the match and the id.
fn asset_target_at(md: &str, open: usize) -> Option<(usize, Range<usize>)> {
    let mut at = open + 1;
    let scheme = [("https://", 8), ("http://", 7)]
        .into_iter()
        .find(|(s, _)| starts_with_ignore_case(&md[at..], s))
        .map_or(0, |(_, len)| len);
    if scheme > 0 {
        let host = &md[at + scheme..];
        let host_len = host
            .find(|c: char| c == '/' || c == ')' || is_js_space(c))
            .unwrap_or(host.len());
        if host_len == 0 {
            return None;
        }
        at += scheme + host_len;
    }
    if !starts_with_ignore_case(&md[at..], ASSET_PATH) {
        return None;
    }
    let id = at + ASSET_PATH.len()..at + ASSET_PATH.len() + UUID_LEN;
    let closed = md.as_bytes().get(id.end) == Some(&b')');
    (closed && md.get(id.clone()).is_some_and(is_uuid)).then(|| (id.end + 1, id))
}

/// Every upload link target, left to right: the range of `(…)` and of the id inside it.
/// Prose that mentions the path is not a link target and is skipped.
fn asset_targets(md: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = md[from..].find('(') {
        let open = from + i;
        match asset_target_at(md, open) {
            Some((end, id)) => {
                out.push((open..end, id));
                from = end;
            }
            None => from = open + 1,
        }
    }
    out
}

/// Unique upload ids linked from `markdown`, in order of appearance.
pub(super) fn extract_asset_ids(markdown: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    asset_targets(markdown)
        .into_iter()
        .map(|(_, id)| &markdown[id])
        .filter(|id| seen.insert(*id))
        .map(str::to_owned)
        .collect()
}

/// Points each upload link with a known id at its file in the export, relative to
/// `md_path`; links to other ids are left as they are.
pub(super) fn rewrite_asset_links(
    markdown: &str,
    md_path: &str,
    asset_paths: &HashMap<String, String>,
) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut last = 0;
    for (target, id) in asset_targets(markdown) {
        let id = &markdown[id];
        let Some(path) = asset_paths
            .get(id)
            .or_else(|| asset_paths.get(&id.to_ascii_lowercase()))
        else {
            continue;
        };
        out.push_str(&markdown[last..target.start]);
        out.push_str(&format!(
            "({})",
            encode_link_path(&relative_path(md_path, path))
        ));
        last = target.end;
    }
    out.push_str(&markdown[last..]);
    out
}

/// Percent-encodes what would break a Markdown link target: whitespace, `<`, `>`, `%`,
/// brackets and parentheses.
pub(super) fn encode_link_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if is_js_space(c) || matches!(c, '<' | '>' | '%' | '[' | ']' | '(' | ')') {
            let mut buf = [0; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Escapes `\`, `[` and `]` in link text.
pub(super) fn escape_label(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '[' | ']') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `(prefix{id})` at `at`, the id being 36 hex digits or hyphens: the end of the match
/// and the id.
fn placeholder_target<'a>(md: &'a str, at: usize, prefix: &str) -> Option<(usize, &'a str)> {
    let rest = md[at..].strip_prefix('(')?;
    if !starts_with_ignore_case(rest, prefix) {
        return None;
    }
    let start = at + 1 + prefix.len();
    let id = md.get(start..start + UUID_LEN)?;
    let end = start + UUID_LEN;
    (id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        && md.as_bytes().get(end) == Some(&b')'))
    .then_some((end + 1, id))
}

/// Placeholder links `[label](prefix{id})`, left to right: the range of each and its id.
/// The label has no brackets, so a stray `[` earlier in the text stays out of the match.
fn placeholders<'a>(md: &'a str, prefix: &str) -> Vec<(Range<usize>, &'a str)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = md[from..].find('[') {
        let open = from + i;
        let Some(j) = md[open + 1..].find(['[', ']']) else {
            break;
        };
        let close = open + 1 + j;
        if md.as_bytes()[close] == b'[' {
            from = close;
            continue;
        }
        match placeholder_target(md, close + 1, prefix) {
            Some((end, id)) => {
                out.push((open..end, id));
                from = end;
            }
            None => from = close + 1,
        }
    }
    out
}

/// Replaces each placeholder with `replace(page id)`; the id is `None` when it isn't a UUID.
fn replace_placeholders(
    md: &str,
    prefix: &str,
    mut replace: impl FnMut(Option<Id>) -> String,
) -> String {
    let mut out = String::with_capacity(md.len());
    let mut last = 0;
    for (range, id) in placeholders(md, prefix) {
        out.push_str(&md[last..range.start]);
        out.push_str(&replace(Id::parse_str(id).ok()));
        last = range.end;
    }
    out.push_str(&md[last..]);
    out
}

fn link(label: &str, from_file: &str, to_file: &str) -> String {
    format!(
        "[{}]({})",
        escape_label(label),
        encode_link_path(&relative_path(from_file, to_file))
    )
}

/// Replaces `[[page link]]` placeholders with a link to the target's file (relative to
/// `file_path`), or its plain title when the target isn't exported. The label is the
/// emoji icon and title.
pub(super) fn rewrite_page_links(
    markdown: &str,
    file_path: &str,
    page_paths: &HashMap<Id, String>,
    pages: &HashMap<Id, &ExportPage>,
) -> String {
    replace_placeholders(markdown, PAGE_LINK_PREFIX, |id| {
        let page = id.and_then(|id| pages.get(&id));
        let label = format!(
            "{}{}",
            emoji_prefix(page.and_then(|p| p.icon.as_deref())),
            page.map_or(UNTITLED, |p| p.display_title())
        );
        match id.and_then(|id| page_paths.get(&id)) {
            Some(path) => link(&label, file_path, path),
            None => label,
        }
    })
}

/// Replaces sub-page block placeholders with a link to the child's file (relative to
/// `file_path`), or plain text when the child isn't exported. The label is the emoji icon
/// (📄 without one) and title. Also returns the children it linked, which the "Sub-pages"
/// list then skips.
pub(super) fn rewrite_subpage_links(
    markdown: &str,
    file_path: &str,
    child_paths: &HashMap<Id, String>,
    pages: &HashMap<Id, &ExportPage>,
) -> (String, HashSet<Id>) {
    let mut linked = HashSet::new();
    let markdown = replace_placeholders(markdown, SUBPAGE_LINK_PREFIX, |id| {
        let page = id.and_then(|id| pages.get(&id));
        let icon = page
            .and_then(|p| emoji_of(p.icon.as_deref()))
            .unwrap_or("📄");
        let label = format!("{icon} {}", page.map_or(UNTITLED, |p| p.display_title()));
        match id.and_then(|id| child_paths.get(&id).map(|path| (id, path))) {
            Some((id, path)) => {
                linked.insert(id);
                link(&label, file_path, path)
            }
            None => label,
        }
    });
    (markdown, linked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::markdown::blocks_to_markdown;
    use crate::doc::{Block, BlockProps, BlockType};
    use crate::rich::{MarkPatch, RichText};

    const ID: &str = "123e4567-e89b-12d3-a456-426614174000";
    const ID2: &str = "223e4567-e89b-12d3-a456-426614174001";
    const A: &str = "11111111-1111-4111-8111-111111111111";
    const B: &str = "22222222-2222-4222-8222-222222222222";
    const C: &str = "33333333-3333-4333-8333-333333333333";

    fn id(s: &str) -> Id {
        Id::parse_str(s).unwrap()
    }

    fn page(id_text: &str, title: &str, icon: Option<&str>) -> ExportPage {
        ExportPage {
            id: id(id_text),
            parent_id: None,
            title: title.into(),
            icon: icon.map(Into::into),
            position: "a".into(),
        }
    }

    fn by_id(pages: &[ExportPage]) -> HashMap<Id, &ExportPage> {
        pages.iter().map(|p| (p.id, p)).collect()
    }

    fn paths(entries: &[(&str, &str)]) -> HashMap<Id, String> {
        entries
            .iter()
            .map(|(k, v)| (id(k), v.to_string()))
            .collect()
    }

    fn asset_paths(entries: &[(&str, &str)]) -> HashMap<String, String> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn finds_relative_and_absolute_asset_urls() {
        let md = [
            format!("![cap](/api/assets/{ID})"),
            format!("[file.pdf](https://site.example/api/assets/{ID2})"),
            format!("![dup](http://localhost:3000/api/assets/{ID})"),
        ]
        .join("\n");
        assert_eq!(extract_asset_ids(&md), [ID, ID2]);
    }

    #[test]
    fn ignores_external_urls_and_prose() {
        assert!(extract_asset_ids("![x](https://example.com/pic.png)").is_empty());
        assert!(extract_asset_ids(&format!("see /api/assets/{ID} for details")).is_empty());
        assert!(extract_asset_ids(&format!("(/api/assets/{ID}")).is_empty());
        assert!(extract_asset_ids(&format!("(https:///api/assets/{ID})")).is_empty());
        assert!(extract_asset_ids(&format!("(https://a b/api/assets/{ID})")).is_empty());
        assert!(extract_asset_ids("(/api/assets/abc)").is_empty());
    }

    #[test]
    fn matches_like_the_case_insensitive_pattern() {
        let upper = ID.to_uppercase();
        assert_eq!(
            extract_asset_ids(&format!(
                "[x](HTTPS://Site/API/Assets/{upper}) ((/api/assets/{ID2})"
            )),
            [upper.as_str(), ID2]
        );
    }

    #[test]
    fn finds_what_blocks_to_markdown_writes() {
        let image = Block {
            props: BlockProps {
                asset: ID.into(),
                caption: "a (pic)".into(),
                ..Default::default()
            },
            ..Block::new(BlockType::Image)
        };
        let file = Block {
            props: BlockProps {
                asset: ID2.into(),
                name: "doc.pdf".into(),
                ..Default::default()
            },
            ..Block::new(BlockType::File)
        };
        assert_eq!(
            extract_asset_ids(&blocks_to_markdown(&[image, file])),
            [ID, ID2]
        );
    }

    #[test]
    fn rewrites_to_a_depth_aware_relative_path() {
        let out = rewrite_asset_links(
            &format!("![pic](/api/assets/{ID})"),
            "Root/Child/Child.md",
            &asset_paths(&[(ID, &format!("assets/{ID}-pic.png"))]),
        );
        assert_eq!(out, format!("![pic](../../assets/{ID}-pic.png)"));
    }

    #[test]
    fn rewrites_absolute_urls_and_links() {
        let out = rewrite_asset_links(
            &format!("[f](https://site.example/api/assets/{ID})"),
            "Doc.md",
            &asset_paths(&[(ID, &format!("assets/{ID}-f.pdf"))]),
        );
        assert_eq!(out, format!("[f](assets/{ID}-f.pdf)"));
    }

    #[test]
    fn rewrites_an_uppercase_id_through_its_lowercase_path() {
        let out = rewrite_asset_links(
            &format!("![x](/api/assets/{})", ID.to_uppercase()),
            "Doc.md",
            &asset_paths(&[(ID, "assets/x.png")]),
        );
        assert_eq!(out, "![x](assets/x.png)");
    }

    #[test]
    fn leaves_unknown_ids_untouched() {
        let md = format!("![pic](/api/assets/{ID}) and ![b](/api/assets/{ID2})");
        assert_eq!(rewrite_asset_links(&md, "Doc.md", &HashMap::new()), md);
        assert_eq!(
            rewrite_asset_links(&md, "Doc.md", &asset_paths(&[(ID2, "assets/b.png")])),
            format!("![pic](/api/assets/{ID}) and ![b](assets/b.png)")
        );
    }

    #[test]
    fn percent_encodes_what_would_break_a_link() {
        let out = rewrite_asset_links(
            &format!("![pic](/api/assets/{ID})"),
            "Doc.md",
            &asset_paths(&[(ID, &format!("assets/{ID}-my pic (1).png"))]),
        );
        assert_eq!(out, format!("![pic](assets/{ID}-my%20pic%20%281%29.png)"));
    }

    #[test]
    fn encodes_link_paths() {
        assert_eq!(encode_link_path("a%b (c)/d.md"), "a%25b%20%28c%29/d.md");
        assert_eq!(
            encode_link_path("<[x]>\t\u{a0}é.md"),
            "%3C%5Bx%5D%3E%09%C2%A0é.md"
        );
    }

    #[test]
    fn links_exported_pages_and_falls_back_to_the_title() {
        let pages = [
            page(A, "Roadmap [Q4]", Some("🗺️")),
            page(B, "Not exported", None),
        ];
        let md = format!(
            "See [page](notes-page:{A}), [page](notes-page:{B}) and [page](notes-page:{C})."
        );
        assert_eq!(
            rewrite_page_links(
                &md,
                "Team/Notes.md",
                &paths(&[(A, "Plans/Roadmap.md")]),
                &by_id(&pages)
            ),
            "See [🗺️ Roadmap \\[Q4\\]](../Plans/Roadmap.md), Not exported and Untitled."
        );
    }

    #[test]
    fn page_links_from_blocks_to_markdown() {
        let mut text = RichText::plain("a [b see Plans");
        text.format(9..14, &MarkPatch::Page(Some(A.into())));
        let md = blocks_to_markdown(&[Block {
            text,
            ..Block::new(BlockType::Paragraph)
        }]);
        let pages = [page(A, "Plans", None)];
        assert_eq!(
            rewrite_page_links(&md, "Notes.md", &paths(&[(A, "Plans.md")]), &by_id(&pages)),
            "a \\[b see [Plans](Plans.md)\n"
        );
    }

    #[test]
    fn placeholder_ids_must_be_36_hex_digits_or_hyphens() {
        let pages = [page(A, "A", None)];
        let md = format!(
            "[page](notes-page:{}) [page](notes-page:{A}x) [p](NOTES-PAGE:{A}) [page](notes-page:{})",
            &A[1..],
            "-".repeat(36)
        );
        assert_eq!(
            rewrite_page_links(&md, "x.md", &HashMap::new(), &by_id(&pages)),
            format!(
                "[page](notes-page:{}) [page](notes-page:{A}x) A Untitled",
                &A[1..]
            )
        );
    }

    #[test]
    fn links_an_exported_sub_page() {
        let pages = [page(A, "Child Notes", Some("📝")), page(B, "", None)];
        let (md, linked) = rewrite_subpage_links(
            &format!("Intro\n\n[subpage](notes-subpage:{A})\n"),
            "Root/Root.md",
            &paths(&[(A, "Root/Child Notes.md")]),
            &by_id(&pages),
        );
        assert_eq!(md, "Intro\n\n[📝 Child Notes](Child%20Notes.md)\n");
        assert_eq!(linked, HashSet::from([id(A)]));
    }

    #[test]
    fn writes_plain_text_for_a_sub_page_that_isnt_exported() {
        let pages = [page(A, "Child Notes", Some("ms:home")), page(B, "", None)];
        let (md, linked) = rewrite_subpage_links(
            &format!("[subpage](notes-subpage:{B})"),
            "Root.md",
            &HashMap::new(),
            &by_id(&pages),
        );
        assert_eq!(md, "📄 Untitled");
        assert!(linked.is_empty());
        let (md, _) = rewrite_subpage_links(
            &format!("[subpage](notes-subpage:{A})"),
            "Root.md",
            &HashMap::new(),
            &by_id(&pages),
        );
        assert_eq!(md, "📄 Child Notes");
    }

    #[test]
    fn handles_an_unknown_sub_page() {
        let (md, _) = rewrite_subpage_links(
            &format!("[subpage](notes-subpage:{C})"),
            "Root.md",
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(md, "📄 Untitled");
    }

    #[test]
    fn page_and_sub_page_placeholders_do_not_mix() {
        let pages = [page(A, "A", None)];
        let md = format!("[subpage](notes-subpage:{A}) [page](notes-page:{A})");
        assert_eq!(
            rewrite_page_links(&md, "x.md", &HashMap::new(), &by_id(&pages)),
            format!("[subpage](notes-subpage:{A}) A")
        );
    }
}
