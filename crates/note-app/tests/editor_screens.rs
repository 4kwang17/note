//! Every block type, the gutter, the formatting toolbar, block selection and the `[[`
//! picker, rendered headlessly: `cargo test -p note-app --test editor_screens -- --nocapture`.


use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::editor::CursorReq;
use note_app::prefs::ServerChoice;
use note_core::doc::{BlockProps, BlockType, NewBlock, Placement, ROOT, TextTarget};
use note_core::rich::{MarkPatch, Marks, RichText};

mod common;

use common::{local_account, shot_hovering, wait};

fn styled(parts: &[(&str, Marks)]) -> RichText {
    RichText::from_segments(parts.iter().map(|(t, m)| (*t, m.clone())))
}

#[test]
fn all_blocks() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
    }
    let mut h = Harness::builder().with_size([1280.0, 1500.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.server = ServerChoice::Local;
        local_account(st, "kim@example.com", "Kim");
    }
    wait(&mut h, "first page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    let other = h.state().state.editor.as_ref().unwrap().page_id;

    let first = h.state().state.editor.as_ref().map(|e| e.page_id);
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && Some(e.page_id) != first));
    let page = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.set_title(page, "All the blocks".into());

    // Build a body with every kind of block.
    {
        let st = &mut h.state_mut().state;
        let ed = st.editor.as_mut().unwrap();
        let bold = Marks::bold();
        let italic = Marks { italic: true, ..Default::default() };
        let code = Marks { code: true, ..Default::default() };
        let link = Marks { link: Some("https://example.com".into()), ..Default::default() };
        let page_link = Marks { page: Some(other.to_string()), ..Default::default() };
        let red = Marks { color: Some("red".into()), ..Default::default() };
        let hl = Marks { highlight: Some("yellow".into()), ..Default::default() };
        let mut table = NewBlock::table(3, 3);
        for (r, row) in [["Day", "Run", "Sleep"], ["Mon", "5 km", "7h 30m"], ["Tue", "—", "8h"]].iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                table.rows[r][c] = RichText::plain(cell);
            }
        }
        let blocks = vec![
            NewBlock::paragraph(styled(&[("Plain, ", Marks::default()), ("bold", bold), (", ", Marks::default()), ("italic", italic), (", ", Marks::default()), ("code", code), (", a ", Marks::default()), ("link", link), (", ", Marks::default()), ("red", red), (" and ", Marks::default()), ("highlight", hl), (".", Marks::default())])),
            NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(1)).with_text(RichText::plain("Heading one")),
            NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(RichText::plain("Heading two")),
            NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(3)).with_text(RichText::plain("Heading three")),
            NewBlock::new(BlockType::Bullet).with_text(RichText::plain("A bullet")).with_children(vec![
                NewBlock::new(BlockType::Bullet).with_text(RichText::plain("Nested bullet")).with_children(vec![NewBlock::new(BlockType::Bullet).with_text(RichText::plain("Deeper"))]),
            ]),
            NewBlock::new(BlockType::Numbered).with_text(RichText::plain("First")),
            NewBlock::new(BlockType::Numbered).with_text(RichText::plain("Second")).with_children(vec![NewBlock::new(BlockType::Numbered).with_text(RichText::plain("Second · a"))]),
            NewBlock::new(BlockType::Todo).with_text(RichText::plain("Open task")),
            NewBlock { props: BlockProps { checked: true, ..Default::default() }, ..NewBlock::new(BlockType::Todo).with_text(RichText::plain("Done task")) },
            NewBlock::new(BlockType::Toggle).with_text(RichText::plain("A toggle (closed)")).with_children(vec![NewBlock::paragraph(RichText::plain("Hidden inside"))]),
            NewBlock::new(BlockType::Quote).with_text(RichText::plain("A quote, set apart from the text.")),
            NewBlock::new(BlockType::Callout).with_props(BlockProps::callout()).with_text(RichText::plain("A callout with a tip in it.")),
            NewBlock::new(BlockType::Code).with_props(BlockProps { language: "rs".into(), ..Default::default() }).with_text(RichText::plain("fn main() {\n    println!(\"hello, 세계\");\n}")),
            NewBlock::new(BlockType::Divider),
            table,
            NewBlock::new(BlockType::Equation).with_text(RichText::plain("E = mc^2")),
            NewBlock::new(BlockType::Subpage).with_props(BlockProps::subpage(&other.to_string())),
            NewBlock::paragraph(styled(&[("See ", Marks::default()), ("Getting started", page_link), (" for more.", Marks::default())])),
            NewBlock::new(BlockType::Image),
            NewBlock::new(BlockType::File),
        ];
        {
            let doc = ed.session.blocks.clone();
            let mut txn = ed.session.txn();
            let existing: Vec<String> = doc.children_of(&txn, ROOT).into_iter().map(|(id, _)| id).collect();
            for id in existing {
                doc.remove(&mut txn, &id);
            }
            doc.insert_many(&mut txn, &blocks, &Placement::End(ROOT.into()));
        }
        ed.mark_dirty();
        ed.flush(&st.net);
    }
    h.run_steps(6);
    shot_hovering(&mut h, "10-all-blocks");

    // Hover a block: the gutter appears.
    let rect = h.state().state.editor.as_ref().unwrap().row_rects[4].1;
    h.hover_at(rect.left_center() + egui::vec2(40.0, 0.0));
    h.run_steps(4);
    shot_hovering(&mut h, "11-gutter");

    // Hover a code block (its language and copy button show) and a sub-page link (its row lights up).
    for (kind, name) in [(BlockType::Code, "11b-code-hover"), (BlockType::Subpage, "11c-subpage-hover")] {
        let rect = {
            let ed = h.state().state.editor.as_ref().unwrap();
            let i = ed.rows.iter().position(|r| r.block.kind == kind).unwrap();
            ed.row_rects[i].1
        };
        h.hover_at(rect.left_center() + egui::vec2(50.0, 0.0));
        h.run_steps(4);
        shot_hovering(&mut h, name);
    }

    // Select a word: the formatting toolbar.
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let id = ed.rows[0].block.id.clone();
        ed.pending_focus = Some((TextTarget::block(&id), CursorReq::Range(7, 11)));
    }
    h.remove_cursor();
    h.run_steps(6);
    shot_hovering(&mut h, "12-toolbar");

    // ⌘K on the selection, type an address, Enter: the word becomes a link.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    assert!(h.state().state.editor.as_ref().unwrap().ui_link_edit_open(), "⌘K opens the link field");
    for c in "example.org".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    shot_hovering(&mut h, "12b-link-field");
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    {
        let ed = h.state().state.editor.as_ref().unwrap();
        let linked = ed.rows[0].block.text.segments().any(|s| s.text == "bold" && s.marks.link.as_deref() == Some("https://example.org"));
        assert!(linked, "Enter applies the link: {:?}", ed.rows[0].block.text);
    }

    // The toolbar names the block's kind; its menu turns the block into another.
    let heading = h.state().state.editor.as_ref().unwrap().rows[1].block.id.clone();
    h.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&heading), CursorReq::Range(0, 7)));
    h.run_steps(6);
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label_contains("Heading 1").click();
    }
    h.step();
    h.run_steps(3);
    shot_hovering(&mut h, "12c-turn-into");
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label_contains("Heading 2").click();
    }
    h.run_steps(4);
    {
        let ed = h.state().state.editor.as_ref().unwrap();
        assert_eq!((ed.rows[1].block.kind, ed.rows[1].block.props.level), (BlockType::Heading, 2));
        assert_eq!(ed.caret.as_ref().map(|c| (c.1.min(c.2), c.1.max(c.2))), Some((0, 7)), "the text stays selected");
    }
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.cmds.push(note_app::editor::Cmd::SetType { id: heading.clone(), kind: BlockType::Heading, props: BlockProps::heading(1) });
        ed.apply_cmds();
    }
    // A toolbar button pressed and released over two frames, as a mouse does: the click
    // takes the focus from the text, and the toolbar stays for it.
    h.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&heading), CursorReq::Range(0, 7)));
    h.run_steps(6);
    let bold = {
        use egui_kittest::kittest::Queryable;
        h.get_by_label(egui_material_icons::icons::ICON_FORMAT_BOLD.codepoint).rect().center()
    };
    h.event(egui::Event::PointerMoved(bold));
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: bold, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        h.run_steps(2);
    }
    {
        let ed = h.state().state.editor.as_ref().unwrap();
        assert!(ed.rows[1].block.text.common_marks(0..7).bold, "the toolbar's B made it bold");
    }

    // Format the selection through the editor (⌘B equivalent).
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let id = ed.rows[0].block.id.clone();
        ed.cmds.push(note_app::editor::Cmd::Format { target: TextTarget::block(&id), range: 0..5, patch: MarkPatch::Underline(true) });
        ed.apply_cmds();
    }

    // Block selection of a few blocks: drag a box from the empty margin across them.
    h.ctx.memory_mut(egui::Memory::stop_text_input);
    h.run_steps(2);
    let (want, from, to) = {
        let ed = h.state().state.editor.as_ref().unwrap();
        let (r5, r7) = (ed.row_rects[5].1, ed.row_rects[7].1);
        (ed.rows[5..8].iter().map(|r| r.block.id.clone()).collect::<Vec<_>>(), egui::pos2(r5.left() - 80.0, r5.top() + 2.0), egui::pos2(r7.left() + 160.0, r7.center().y))
    };
    h.drag_at(from);
    h.run_steps(2);
    for k in 1..=8 {
        h.hover_at(from + (to - from) * (k as f32 / 8.0));
        h.step();
    }
    shot_hovering(&mut h, "13-block-selection");
    h.drop_at(to);
    h.run_steps(3);
    assert_eq!(h.state().state.editor.as_ref().unwrap().selected, want, "the box selects the blocks it touches");

    // `[[` picker in the last paragraph.
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.selected.clear();
        let row = ed.rows.iter().find(|r| r.block.text.as_str().starts_with("See ")).unwrap().block.id.clone();
        ed.pending_focus = Some((TextTarget::block(&row), CursorReq::End));
    }
    h.run_steps(4);
    for c in [" ", "[", "[", "G"] {
        h.event(egui::Event::Text(c.into()));
        h.step();
    }
    h.run_steps(4);
    assert!(h.state().state.editor.as_ref().unwrap().picker.is_some(), "the [[ picker opens");
    shot_hovering(&mut h, "14-link-picker");
    h.key_press(egui::Key::Enter);
    h.run_steps(6);
    let linked = h.state().state.editor.as_ref().unwrap().linked_pages();
    assert!(linked.contains(&other.to_string()), "choosing a page inserts a page link: {linked:?}");

    // The table of contents: hover the rail, pick a heading, the page jumps to it.
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Table of contents").hover();
    }
    h.run_steps(3);
    shot_hovering(&mut h, "16-table-of-contents");
    let heading3 = h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| r.block.text.as_str() == "Heading three").unwrap().block.id.clone();
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Heading three").click();
    }
    h.step();
    assert_eq!(h.state().state.editor.as_ref().unwrap().scroll_to.as_deref(), Some(heading3.as_str()), "choosing a heading asks the page to scroll");
    h.run_steps(2);
    assert!(h.state().state.editor.as_ref().unwrap().scroll_to.is_none(), "…and the page did");
    h.remove_cursor();
    h.run_steps(2);

    // The table: the bars beside and below add a column and a row; a column's right edge
    // resizes it; the handles' menus move and delete rows and columns.
    let table_rect = |h: &Harness<'_, NotesApp>| {
        let ed = h.state().state.editor.as_ref().unwrap();
        let i = ed.rows.iter().position(|r| r.block.kind == BlockType::Table).unwrap();
        (ed.rows[i].block.clone(), ed.row_rects[i].1)
    };
    let (_, rect) = table_rect(&h);
    h.hover_at(rect.left_top() + egui::vec2(40.0, 20.0));
    h.run_steps(4);
    shot_hovering(&mut h, "17-table-hover");
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Add a column").click();
    }
    h.run_steps(4);
    assert_eq!(table_rect(&h).0.columns(), 4, "the bar beside adds a column");
    let edge = {
        use egui_kittest::kittest::Queryable;
        h.get_all_by_label("Resize column").next().unwrap().rect().center()
    };
    h.drag_at(edge);
    h.run_steps(2);
    for k in 1..=6 {
        h.hover_at(edge + egui::vec2(20.0 * k as f32, 0.0));
        h.step();
    }
    h.drop_at(edge + egui::vec2(120.0, 0.0));
    h.run_steps(4);
    let (table, rect) = table_rect(&h);
    assert!(table.props.widths.first().is_some_and(|w| *w > 150.0), "dragging the edge widens the column: {:?}", table.props.widths);
    // The first column's handle: Move right takes its cells and width along.
    h.hover_at(rect.left_top() + egui::vec2(30.0, 12.0));
    h.run_steps(3);
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Column options").click();
    }
    h.run_steps(3);
    shot_hovering(&mut h, "18-table-column-menu");
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label_contains("Move right").click();
    }
    h.run_steps(4);
    let (table, _) = table_rect(&h);
    assert_eq!((table.rows[0][1].as_str(), table.props.widths.get(1).is_some_and(|w| *w > 150.0)), ("Day", true), "the column moved with its width: {:?}", table.props.widths);
    // The menu stays open, on the moved column.
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label_contains("Delete column").click();
    }
    h.run_steps(4);
    let (table, rect) = table_rect(&h);
    assert_eq!((table.columns(), table.rows[0][0].as_str(), table.props.widths.as_slice()), (3, "Run", &[][..]), "Delete column takes it and its width");
    // A row's handle: Insert below.
    h.hover_at(rect.left_top() + egui::vec2(20.0, 50.0));
    h.run_steps(3);
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Row options").click();
    }
    h.run_steps(3);
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label_contains("Insert below").click();
    }
    h.run_steps(4);
    assert_eq!(table_rect(&h).0.rows.len(), 4, "Insert below adds a row");
    h.remove_cursor();
    h.run_steps(2);

    // Dark mode.
    {
        let st = &mut h.state_mut().state;
        st.prefs.theme = note_app::theme::ThemePref::Dark;
        st.apply_theme();
    }
    h.run_steps(4);
    shot_hovering(&mut h, "15-all-blocks-dark");
    h.state_mut().state.shutdown();
}
