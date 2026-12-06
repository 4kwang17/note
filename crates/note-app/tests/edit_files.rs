//! Editing the computer's text files where Files shows them, like a code editor: typing changes
//! the text (code highlighted), ⌘S saves it as it was written (encoding, line breaks), unsaved
//! changes stay while other files are shown and are marked, a change on disk meanwhile asks, a
//! Markdown file is a page until Edit, a read-only file isn't changed, and closing the window
//! with unsaved changes asks first. Saves screenshots:
//! `cargo test -p note-app --test edit_files -- --nocapture`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::ui::files::{Shown, TextView, View};

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// The text file shown, if one is.
fn text(st: &State) -> Option<&TextView> {
    match &st.files.view {
        View::Shown(s) => match s.as_ref() {
            Shown::Text(t) => Some(t),
            _ => None,
        },
        _ => None,
    }
}

/// Picks `path` in the sidebar's tree and waits for its text.
fn pick(h: &mut Harness<'_, NotesApp>, path: &Path) {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    h.get_all_by_label(&name).find(|n| n.rect().right() < 300.0).unwrap_or_else(|| panic!("{name} in the tree")).click();
    let path = path.to_path_buf();
    wait(h, &name, move |st| st.route == Route::File(path.clone()) && text(st).is_some());
}

fn type_text(h: &mut Harness<'_, NotesApp>, s: &str) {
    for c in s.chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.run_steps(2);
}

/// Puts the caret at the start of the file's text.
fn to_start(h: &mut Harness<'_, NotesApp>) {
    h.get_by_label("File text").click();
    h.run_steps(2);
    for _ in 0..12 {
        h.key_press(Key::ArrowUp);
    }
    h.key_press(Key::Home);
    h.run_steps(2);
}

fn save(h: &mut Harness<'_, NotesApp>) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(3);
}

/// Closes the window as its close button would; whether the app stopped it.
fn close_window(h: &mut Harness<'_, NotesApp>) -> bool {
    h.input_mut().viewports.get_mut(&ViewportId::ROOT).unwrap().events.push(ViewportEvent::Close);
    h.step();
    sent(h, &ViewportCommand::CancelClose)
}

fn sent(h: &Harness<'_, NotesApp>, command: &ViewportCommand) -> bool {
    h.output().viewport_output.get(&ViewportId::ROOT).is_some_and(|v| v.commands.contains(command))
}

#[test]
fn text_files_are_edited_and_saved_as_they_were() {
    let home = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", base.path());
    }
    let docs = base.path().join("Documents");
    std::fs::create_dir_all(&docs).unwrap();
    let code = docs.join("main.rs");
    std::fs::write(&code, "fn main() {\r\n    let n = 3; // three\r\n    println!(\"{n}\");\r\n}\r\n").unwrap();
    let memo = docs.join("memo.txt");
    std::fs::write(&memo, encoding_rs::EUC_KR.encode("한글 메모\n").0).unwrap();
    let notes = docs.join("notes.md");
    std::fs::write(&notes, "# Plans\n\nSome **bold** words.\n").unwrap();
    let locked = docs.join("locked.txt");
    std::fs::write(&locked, "do not touch\n").unwrap();
    let empty_md = docs.join("scratch.md");
    std::fs::write(&empty_md, "").unwrap();
    let script = docs.join("app.ts");
    std::fs::write(&script, "function greet(name: string) {\n  const msg = \"hi \" + name;\n  return msg;\n}\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o444)).unwrap();
    }

    let mut h = Harness::builder().with_size([1200.0, 780.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(base.path().join("NOTE")).expect("vault");
    wait(&mut h, "the vault", |st| st.tree_loaded);
    h.get_all_by_label("Home").find(|n| n.rect().right() < 300.0).unwrap().click();
    h.run_steps(3);
    h.get_all_by_label("Documents").find(|n| n.rect().right() < 300.0).unwrap().click();
    h.run_steps(3);

    // Code: typed into, highlighted; saved with its CRLF line breaks.
    pick(&mut h, &code);
    assert!(text(&h.state().state).is_some_and(|t| t.text.starts_with("fn main() {\n") && t.read_only.is_none() && !t.dirty()), "read with \\n line breaks");
    to_start(&mut h);
    type_text(&mut h, "// Hello");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| t.dirty() && t.text.starts_with("// Hello\nfn main()")));
    assert!(h.query_by_label("● Not saved").is_some());
    assert!(h.state().state.files.unsaved(&code));
    shot(&mut h, "edit-01-code");
    save(&mut h);
    assert_eq!(std::fs::read_to_string(&code).unwrap(), "// Hello\r\nfn main() {\r\n    let n = 3; // three\r\n    println!(\"{n}\");\r\n}\r\n");
    assert!(text(&h.state().state).is_some_and(|t| !t.dirty()) && h.query_by_label("● Not saved").is_none());

    // EUC-KR stays EUC-KR, until it's given what it can't hold: then UTF-8, with a word.
    pick(&mut h, &memo);
    to_start(&mut h);
    type_text(&mut h, "새 ");
    save(&mut h);
    assert_eq!(std::fs::read(&memo).unwrap(), encoding_rs::EUC_KR.encode("새 한글 메모\n").0.into_owned());
    type_text(&mut h, "😀");
    save(&mut h);
    assert_eq!(std::fs::read_to_string(&memo).unwrap(), "새 😀한글 메모\n");
    assert!(h.state().state.toasts.iter().any(|t| t.text.contains("as UTF-8")), "says why");

    // Unsaved changes stay while another file is shown (marked in the tree), and come back.
    pick(&mut h, &code);
    to_start(&mut h);
    type_text(&mut h, "x");
    pick(&mut h, &memo);
    assert!(h.state().state.files.unsaved(&code) && !h.state().state.files.unsaved(&memo));
    shot(&mut h, "edit-02-unsaved-in-tree");
    pick(&mut h, &code);
    assert!(text(&h.state().state).is_some_and(|t| t.dirty() && t.text.starts_with("x// Hello")), "the draft, not the file");

    // Changed on disk meanwhile: asked, not read over. Keep mine, then save over it.
    std::fs::write(&code, "changed elsewhere\n").unwrap();
    wait(&mut h, "the change noticed", |st| text(st).is_some_and(|t| t.changed_on_disk));
    assert!(text(&h.state().state).is_some_and(|t| t.text.starts_with("x// Hello")));
    shot(&mut h, "edit-03-changed-on-disk");
    h.get_by_label("Keep mine").click();
    h.run_steps(2);
    save(&mut h);
    assert!(std::fs::read_to_string(&code).unwrap().starts_with("x// Hello\r\n"));
    // Or read it again.
    to_start(&mut h);
    type_text(&mut h, "y");
    std::fs::write(&code, "changed again\n").unwrap();
    wait(&mut h, "the second change", |st| text(st).is_some_and(|t| t.changed_on_disk));
    h.get_by_label("Reload").click();
    wait(&mut h, "the file read again", |st| text(st).is_some_and(|t| t.text == "changed again\n" && !t.dirty() && !t.changed_on_disk));

    // Markdown: a page until Edit; Split shows live preview beside the source; Preview shows the edit.
    pick(&mut h, &notes);
    assert!(h.query_by_label_contains("words.").is_some() && h.query_by_label("File text").is_none(), "as a page");
    h.get_by_label("Edit").click();
    h.run_steps(3);
    assert!(text(&h.state().state).is_some_and(|t| t.editing));
    to_start(&mut h);
    h.key_press(Key::ArrowDown);
    h.key_press(Key::ArrowDown);
    h.key_press(Key::End);
    type_text(&mut h, " More here.");
    shot(&mut h, "edit-04-markdown-source");
    h.get_by_label("Split").click();
    h.run_steps(3);
    assert!(text(&h.state().state).is_some_and(|t| t.split));
    assert!(h.query_by_label_contains("More here.").is_some(), "live split preview shows the edit");
    shot(&mut h, "edit-06-markdown-split");
    h.get_by_label("Preview").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("More here.").is_some(), "the page view shows the edit");
    h.get_by_label("Save").click();
    h.run_steps(3);
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "# Plans\n\nSome **bold** words. More here.\n");

    // Empty Markdown opens straight into the editor, ready to type and save.
    pick(&mut h, &empty_md);
    assert!(text(&h.state().state).is_some_and(|t| t.editing && t.text.is_empty()));
    to_start(&mut h);
    type_text(&mut h, "# Scratch");
    save(&mut h);
    assert_eq!(std::fs::read_to_string(&empty_md).unwrap(), "# Scratch");

    // Code-editor features on TypeScript: auto-indent Enter, multi-line Tab/⇧Tab, ⌘/ comments,
    // ⌥↓ moving lines, ⌘Z undo, and ⌘F / Replace.
    pick(&mut h, &script);
    to_start(&mut h);
    h.key_press(Key::End);
    h.key_press(Key::Enter);
    h.run_steps(2);
    type_text(&mut h, "const a = 1;");
    assert!(text(&h.state().state).is_some_and(|t| t.text.contains("{\n  const a = 1;\n")), "Enter auto-indents after {{");
    // ⌘/ toggles line comment on the current line, and ⌘Z undoes it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| t.text.contains("  // const a = 1;\n")));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| t.text.contains("  const a = 1;\n") && !t.text.contains("// const a")));
    // Select two lines and indent / outdent with Tab and ⇧Tab without deleting them.
    h.key_press(Key::Home);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.key_press_modifiers(Modifiers::SHIFT, Key::End);
    h.run_steps(2);
    h.key_press(Key::Tab);
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| t.text.contains("    const a = 1;\n    const msg =")));
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| t.text.contains("  const a = 1;\n  const msg =")));
    // ⌥↓ moves the selected lines down past `return msg;`.
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowDown);
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| t.text.contains("{\n  return msg;\n  const a = 1;")));
    // ⌘F / Find & Replace highlights matches and replaces them.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::F);
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| t.find.open && t.find.replace_open));
    type_text(&mut h, "msg");
    assert!(text(&h.state().state).is_some_and(|t| t.find.matches.len() == 2));
    assert!(h.query_by_label("1 of 2").is_some());
    shot(&mut h, "edit-07-find-replace");
    h.get_by_label("Replace with").click();
    h.run_steps(2);
    type_text(&mut h, "greeting");
    h.get_by_label("Replace all").click();
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| t.text.contains("return greeting;") && !t.text.contains("msg")));
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(text(&h.state().state).is_some_and(|t| !t.find.open));
    save(&mut h);
    assert!(std::fs::read_to_string(&script).unwrap().contains("return greeting;"));

    // A read-only file: shown, not changed.
    #[cfg(unix)]
    {
        pick(&mut h, &locked);
        assert!(text(&h.state().state).is_some_and(|t| t.read_only.is_some()));
        assert!(h.query_by_label("Save").is_none());
        to_start(&mut h);
        type_text(&mut h, "z");
        save(&mut h);
        assert!(text(&h.state().state).is_some_and(|t| t.text == "do not touch\n"));
        assert_eq!(std::fs::read_to_string(&locked).unwrap(), "do not touch\n");
    }

    // Closing with unsaved changes asks: Cancel stays, Save and quit saves and closes.
    pick(&mut h, &code);
    to_start(&mut h);
    type_text(&mut h, "unsaved ");
    pick(&mut h, &memo);
    to_start(&mut h);
    type_text(&mut h, "also ");
    assert!(close_window(&mut h), "the window stays open");
    h.run_steps(2);
    assert!(h.state().state.files.quit_prompt);
    shot(&mut h, "edit-05-quit");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!h.state().state.files.quit_prompt && h.state().state.files.unsaved(&code));
    assert!(close_window(&mut h));
    h.run_steps(2);
    h.get_by_label("Save and quit").click();
    h.step();
    assert!(sent(&h, &ViewportCommand::Close), "then it closes");
    assert!(std::fs::read_to_string(&code).unwrap().starts_with("unsaved changed again"));
    assert!(std::fs::read_to_string(&memo).unwrap().starts_with("also 새"));
    assert!(h.state().state.files.unsaved_files().is_empty());
    // Nothing unsaved: closing isn't stopped.
    assert!(!close_window(&mut h));
    h.state_mut().state.shutdown();
}
