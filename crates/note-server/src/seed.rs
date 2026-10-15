//! What a new workspace starts with: the default foods, and for a new account a
//! "Getting started" page.

use note_core::api::Id;
use note_core::doc::{BlockDoc, BlockProps, BlockType, NewBlock, Placement, ROOT, extract};
use note_core::rich::{MarkPatch, Marks, RichText};
use rusqlite::{Transaction, params};
use yrs::{Doc, ReadTxn, StateVector, Transact};

use crate::db::{self, id_str};
use crate::error::ApiResult;
use crate::pages::insert_page;

pub fn seed_workspace(tx: &Transaction, workspace: Id, user: Id, personal: bool) -> ApiResult<()> {
    seed_foods(tx, workspace)?;
    if personal {
        welcome_page(tx, workspace, user, false)?;
    }
    Ok(())
}

/// The "Getting started" page; a vault's says where its files are instead of how to share.
pub fn welcome_page(tx: &Transaction, workspace: Id, user: Id, vault: bool) -> ApiResult<()> {
    {
        let body = welcome_body(vault);
        let id = Id::new_v4();
        insert_page(tx, id, workspace, None, "Getting started", Some("👋"), "a0", user, Some(&body))?;
        // Searchable from the start, as a saved body is.
        let doc = crate::docs::doc_from_state(Some(&body));
        let text = extract::plain_text(&BlockDoc::new(&doc).read(&doc.transact()));
        tx.execute("UPDATE pages SET content_text = ? WHERE id = ?", params![text, id_str(id)])?;
        crate::search::index_body(tx, id, &text)?;
    }
    Ok(())
}

fn seed_foods(tx: &Transaction, workspace: Id) -> ApiResult<()> {
    let now = db::now_ts();
    for food in note_core::health::default_foods() {
        tx.execute(
            "INSERT INTO health_foods (id, workspace_id, created_by, name, brand, unit, serving_amount, nutrients, created_at, updated_at)
             VALUES (?, ?, NULL, ?, ?, ?, ?, ?, ?, ?)",
            params![
                id_str(Id::new_v4()),
                id_str(workspace),
                food.name,
                food.brand,
                food.unit.as_str(),
                food.serving_amount,
                serde_json::to_string(&food.nutrients).unwrap_or_else(|_| "{}".into()),
                now,
                now
            ],
        )?;
    }
    Ok(())
}

fn text(s: &str) -> RichText {
    RichText::plain(s)
}

/// `s` with `bold` (a substring) in bold.
fn with_bold(s: &str, bold: &str) -> RichText {
    let mut t = RichText::plain(s);
    if let Some(byte) = s.find(bold) {
        let start = s[..byte].chars().count();
        t.format(start..start + bold.chars().count(), &MarkPatch::Bold(true));
    }
    t
}

fn with_code(s: &str, code: &[&str]) -> RichText {
    let mut t = RichText::plain(s);
    for c in code {
        if let Some(byte) = s.find(c) {
            let start = s[..byte].chars().count();
            t.format(start..start + c.chars().count(), &MarkPatch::Code(true));
        }
    }
    t
}

/// The getting-started page body.
pub fn welcome_body(vault: bool) -> Vec<u8> {
    let doc = Doc::new();
    let blocks = BlockDoc::new(&doc);
    let list = |kind: BlockType, items: &[RichText]| items.iter().map(|t| NewBlock::new(kind).with_text(t.clone())).collect::<Vec<_>>();
    let mut content = vec![
        NewBlock::paragraph(text("Welcome to Notes — pages, a calendar, a graph of your links and a health log, all in one place.")),
        NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(text("Writing")),
    ];
    content.extend(list(
        BlockType::Bullet,
        &[
            with_code("Type / for blocks: headings, lists, to-dos, toggles, quotes, code, tables, images and more.", &["/"]),
            with_code("Type [[ to link another page. Links show up under Linked from and in the Graph.", &["[["]),
            with_code("Markdown works as you type: # heading, - list, [] to-do, > quote, ``` code.", &["#", "-", "[]", ">", "```"]),
            text("Select text to format it: ⌘B bold, ⌘I italic, ⌘U underline, ⌘E code, ⌘K link."),
            text("Drag the ⋮⋮ handle beside a block to move it; Tab and ⇧Tab nest it."),
        ],
    ));
    content.push(NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(text("Try it")));
    let mut todos = list(
        BlockType::Todo,
        &[
            with_bold("Create a page with + in the sidebar", "+"),
            text("Open today's note from the Calendar"),
            text("Log a workout in Health"),
        ],
    );
    todos[0].props.checked = false;
    content.extend(todos);
    content.push(
        NewBlock::new(BlockType::Toggle)
            .with_text(text("Keyboard shortcuts"))
            .with_children(list(
                BlockType::Bullet,
                &[text("⌘K  search pages"), text("⌘\\  show or hide the sidebar"), text("⌘Z / ⇧⌘Z  undo and redo"), text("⌘N  new page")],
            )),
    );
    let note = if vault {
        NewBlock::new(BlockType::Callout).with_props(BlockProps { emoji: "📁".into(), ..Default::default() }).with_text(RichText::from_segments([
            ("Every page is a Markdown file in this vault's folder. ", Marks::default()),
            ("Other apps can open and change them too", Marks::bold()),
            ("; Notes picks up the changes.", Marks::default()),
        ]))
    } else {
        NewBlock::new(BlockType::Callout).with_props(BlockProps { emoji: "🔒".into(), ..Default::default() }).with_text(RichText::from_segments([
            ("Pages are private until you share them. ", Marks::default()),
            ("Share", Marks::bold()),
            (" invites people by email, as viewers or editors.", Marks::default()),
        ]))
    };
    content.push(note);
    {
        let mut txn = doc.transact_mut();
        blocks.insert_many(&mut txn, &content, &Placement::End(ROOT.into()));
    }
    doc.transact().encode_state_as_update_v1(&StateVector::default())
}
