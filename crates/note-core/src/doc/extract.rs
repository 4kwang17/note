//! What the server derives from a body: search text, `[[links]]`, files and sub-pages.

use super::{Block, BlockType, DocView};

fn cell_texts(b: &Block) -> impl Iterator<Item = &str> {
    b.rows.iter().flatten().map(super::super::rich::RichText::as_str).filter(|s| !s.is_empty())
}

/// One line per block (children after their parent); blocks without text are skipped.
/// Image captions and file names count as text.
pub fn plain_text(view: &DocView) -> String {
    let mut lines: Vec<String> = Vec::new();
    for (b, _) in view.walk() {
        let line = match b.kind {
            BlockType::Table => cell_texts(b).collect::<Vec<_>>().join(" "),
            BlockType::Image => b.props.caption.clone(),
            BlockType::File => b.props.name.clone(),
            _ => b.text.as_str().to_owned(),
        };
        if !line.trim().is_empty() {
            lines.push(line);
        }
    }
    lines.join("\n")
}

/// Pages linked with `[[…]]` anywhere (tables included), in first-seen order.
pub fn page_links(view: &DocView) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |id: &str| {
        if !id.is_empty() && !out.iter().any(|x| x == id) {
            out.push(id.to_owned());
        }
    };
    for (b, _) in view.walk() {
        for seg in b.text.segments() {
            if let Some(p) = &seg.marks.page {
                push(p);
            }
        }
        for cell in b.rows.iter().flatten() {
            for seg in cell.segments() {
                if let Some(p) = &seg.marks.page {
                    push(p);
                }
            }
        }
    }
    out
}

/// Uploaded files used by image and file blocks.
pub fn asset_ids(view: &DocView) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (b, _) in view.walk() {
        if matches!(b.kind, BlockType::Image | BlockType::File) && !b.props.asset.is_empty() && !out.contains(&b.props.asset) {
            out.push(b.props.asset.clone());
        }
    }
    out
}

/// `(block id, page id)` of every sub-page block, in document order.
pub fn subpage_blocks(view: &DocView) -> Vec<(String, String)> {
    view.walk()
        .into_iter()
        .filter(|(b, _)| b.kind == BlockType::Subpage)
        .map(|(b, _)| (b.id.clone(), b.props.page.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{BlockDoc, NewBlock, Placement, ROOT};
    use crate::rich::{Marks, RichText};
    use yrs::{Doc, Transact};

    #[test]
    fn extracts_text_links_assets() {
        let doc = Doc::new();
        let bd = BlockDoc::new(&doc);
        let mut txn = doc.transact_mut();
        let link = Marks { page: Some("p2".into()), ..Default::default() };
        bd.insert(
            &mut txn,
            &NewBlock::paragraph(RichText::from_segments([("see ", Marks::default()), ("Other", link.clone())])),
            &Placement::End(ROOT.into()),
        );
        let mut table = NewBlock::table(1, 2);
        table.rows[0][1] = RichText::styled("p3", Marks { page: Some("p3".into()), ..Default::default() });
        bd.insert(&mut txn, &table, &Placement::End(ROOT.into()));
        let mut img = NewBlock::new(BlockType::Image);
        img.props.asset = "a1".into();
        img.props.caption = "cap".into();
        bd.insert(&mut txn, &img, &Placement::End(ROOT.into()));
        bd.insert(&mut txn, &NewBlock::paragraph(RichText::styled("again", link)), &Placement::End(ROOT.into()));
        let view = bd.read(&txn);
        assert_eq!(plain_text(&view), "see Other\np3\ncap\nagain");
        assert_eq!(page_links(&view), vec!["p2", "p3"]);
        assert_eq!(asset_ids(&view), vec!["a1"]);
    }
}
