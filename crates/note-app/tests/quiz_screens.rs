//! Quiz blocks and the study site's coloured boxes on a page: answered by clicking and typing,
//! checked, wrong then right. Saves screenshots:
//! `cargo test -p note-app --test quiz_screens -- --nocapture` (`NOTES_SCREENS` picks the folder).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::State;
use note_app::editor::CursorReq;
use note_core::doc::{BlockProps, BlockType, NewBlock, Placement, ROOT, TextTarget};
use note_core::rich::{Marks, RichText};

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("quiz-screens"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().state.toasts.clear();
    h.remove_cursor();
    h.run_steps(3);
    let img = h.render().expect("render");
    let path = dir.join(format!("{name}.png"));
    img.save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(15));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(4);
}

fn quiz(text: &str) -> NewBlock {
    NewBlock::new(BlockType::Quiz).with_text(RichText::plain(text))
}

/// Scrolls the page so the block with this text is near the top.
fn scroll_to(h: &mut Harness<'_, NotesApp>, starts: &str) {
    let ed = h.state_mut().state.editor.as_mut().unwrap();
    let id = ed.rows.iter().find(|r| r.block.text.as_str().starts_with(starts)).map(|r| r.block.id.clone()).expect("the block");
    ed.scroll_to = Some(id);
    h.run_steps(6);
}

#[test]
fn quizzes_and_boxes() {
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1200.0, 1400.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(docs.path().join("Study")).expect("vault");
    wait(&mut h, "the welcome page", |st| st.editor.as_ref().is_some_and(|e| e.synced));

    {
        let st = &mut h.state_mut().state;
        let ed = st.editor.as_mut().unwrap();
        let label = Marks { bold: true, color: Some("indigo".into()), ..Default::default() };
        let title = RichText::from_segments([("DEFINITION", label), ("  ", Marks::default()), ("Open Learner Model (OLM)", Marks::bold())]);
        let pitfall = RichText::from_segments([("COMMON PITFALL", Marks { bold: true, color: Some("red".into()), ..Default::default() }), ("  ", Marks::default()), ("Attitudes are not optional extras", Marks::bold())]);
        let blocks = vec![
            NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(RichText::plain("The unit's map of topics")),
            NewBlock::new(BlockType::Callout).with_props(BlockProps { emoji: "📘".into(), color: "indigo".into(), ..Default::default() }).with_text(title).with_children(vec![NewBlock::paragraph(RichText::plain(
                "The unit's spreadsheet of all the topics of the course in a hierarchical structure, so that you can track your learning yourself.",
            ))]),
            NewBlock::new(BlockType::Callout).with_props(BlockProps { emoji: "⚠️".into(), color: "red".into(), ..Default::default() }).with_text(pitfall).with_children(vec![
                NewBlock::paragraph(RichText::plain("It is tempting to see the attitudes as soft skills next to the real technical work.")),
                NewBlock::new(BlockType::Bullet).with_text(RichText::plain("The OLM classifies them as learning components in their own right.")),
            ]),
            NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(RichText::plain("Quiz")),
            quiz("[mcq]\nA student wants to check the mastery expected by the end of semester. Which region of the spreadsheet answers this?\n\n- [ ] The topic-to-activity mapping\n- [x] The rating for assumed and target mastery\n- [ ] The classification of component types\n\nExplanation: The red region, \"Knowledge level {1..3} or n.a.\", has one column for the start and one for the end of semester."),
            quiz("[multi]\nWhich of these are entries in the **People ++** column? Select all that apply.\n\n- [x] Question setters\n- [x] People affected\n- [ ] Inferred data\n\nExplanation: Inferred data belongs to the data column."),
            quiz("[num]\nTransparency appears in 73 of the 84 guidelines. What percentage is that? (one decimal place)\n\nanswer: 86.9\ntolerance: 0.05\nunit: %\n\nExplanation: $73 / 84 = 0.869$, i.e. 86.9%."),
            quiz("[order]\nArrange from strongest to weakest evidence.\n\n1. Meta-analyses\n2. Randomized controlled trials\n3. Cohort studies\n\nExplanation: Syntheses of many studies come first."),
            quiz("[match]\nMatch each component with its type.\n\n- Machine learning is NOT in scope => Misconception\n- Keen to self-assess => Attitude\n- Skills in statistics => Knowledge (assumed)\n\nExplanation: The green column classifies components."),
            quiz("[tf]\nThe OLM is mainly for staff to grade each student.\n\nanswer: false\n\nExplanation: It is there so that you can track your learning yourself."),
            quiz("[mcq]\nA question whose options were never written."),
        ];
        let doc = ed.session.blocks.clone();
        let mut txn = ed.session.txn();
        let existing: Vec<String> = doc.children_of(&txn, ROOT).into_iter().map(|(id, _)| id).collect();
        for id in existing {
            doc.remove(&mut txn, &id);
        }
        doc.insert_many(&mut txn, &blocks, &Placement::End(ROOT.into()));
        drop(txn);
        ed.mark_dirty();
        ed.flush(&st.net);
    }
    h.run_steps(6);
    assert!(h.query_by_label("Q1").is_some() && h.query_by_label("Multiple choice").is_some());
    assert!(h.query_by_label("Select all that apply").is_some() && h.query_by_label("Match the pairs").is_some());
    assert!(h.query_by_label("[mcq] has one right option; use [multi] for several.").is_none());
    assert!(h.query_by_label("Write the options as \"- [ ] option\", with \"- [x]\" for the right one.").is_some(), "a broken question says what's missing");
    shot(&mut h, "quiz-01-page");

    // A wrong answer, checked: what was right, and why.
    h.get_by_label("The topic-to-activity mapping").click();
    h.run_steps(3);
    h.get_all_by_label("Check").next().expect("Check").click();
    h.run_steps(4);
    assert!(h.query_by_label("Not quite").is_some());
    assert!(h.query_by_label_contains("one column for the start").is_some(), "the explanation");
    scroll_to(&mut h, "[mcq]\nA student");
    shot(&mut h, "quiz-02-wrong");

    // Again, right this time.
    h.get_by_label("\u{e5d5}  Try again").click();
    h.run_steps(3);
    assert!(h.query_by_label("Not quite").is_none());
    h.get_by_label("The rating for assumed and target mastery").click();
    h.run_steps(3);
    h.get_all_by_label("Check").next().expect("Check").click();
    h.run_steps(4);
    assert!(h.query_by_label("Correct").is_some());

    // All that apply: one alone isn't enough.
    h.get_by_label("Question setters").click();
    h.run_steps(2);
    h.get_by_label("People affected").click();
    h.run_steps(2);
    h.get_all_by_label("Check").next().expect("Check").click();
    h.run_steps(4);
    assert_eq!(h.get_all_by_label("Correct").count(), 2);

    // A number, typed with its unit; Enter checks.
    let num = {
        let ed = h.state().state.editor.as_ref().unwrap();
        ed.rows.iter().find(|r| r.block.text.as_str().starts_with("[num]")).map(|r| r.block.id.clone()).unwrap()
    };
    h.ctx.memory_mut(|m| m.request_focus(note_app::editor::quiz::answer_field(&num)));
    h.run_steps(2);
    h.event(egui::Event::Text("86.9".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert_eq!(h.get_all_by_label("Correct").count(), 3);
    scroll_to(&mut h, "[multi]");
    shot(&mut h, "quiz-03-right");

    // The text of a question, edited in place.
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let id = ed.rows.iter().find(|r| r.block.kind == BlockType::Quiz).map(|r| r.block.id.clone()).unwrap();
        ed.pending_focus = Some((TextTarget::block(&id), CursorReq::End));
    }
    h.run_steps(6);
    scroll_to(&mut h, "[mcq]\nA student");
    shot(&mut h, "quiz-04-editing");

    // Dark.
    {
        let st = &mut h.state_mut().state;
        st.prefs.theme = note_app::theme::ThemePref::Dark;
        st.prefs.style = note_app::theme::Style::Study;
        st.prefs.accent = note_app::theme::Accent::Indigo;
        st.apply_theme();
        st.editor.as_mut().unwrap().scroll_to = st.editor.as_ref().unwrap().rows.first().map(|r| r.block.id.clone());
    }
    h.remove_cursor();
    h.run_steps(8);
    shot(&mut h, "quiz-05-dark");
    h.state_mut().state.shutdown();
}
