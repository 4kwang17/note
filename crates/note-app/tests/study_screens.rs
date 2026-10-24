//! The Study view: the study site read by Notes itself, with no web view and no server. Its
//! home, a lecture, a sub-topic with a slide, a diagram and a quiz whose answers count towards
//! mastery, practice, flashcards, the glossary, search, a cheat sheet and progress. Saves
//! screenshots: `cargo test -p note-app --test study_screens -- --nocapture` (`NOTES_SCREENS`
//! picks the folder).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::study::Level;
use note_app::ui::study::View;

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("study-screens"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    h.run_steps(3);
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

/// A slide picture: a grey JPEG.
fn slide_jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(320, 180, image::Rgb([220, 224, 230]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

fn make_site(dir: &Path) -> PathBuf {
    let site = dir.join("study-site");
    let write = |rel: &str, data: &[u8]| {
        let p = site.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    };
    write("content/os/_unit.md", b"---\ntitle: Operating Systems\ntagline: How an OS shares one machine\nicon: cpu\naccent: #3b82f6\norder: 1\n---\nProcesses, scheduling and memory.\n");
    write("content/ml/_unit.md", b"---\ntitle: Machine Learning\ntagline: Learning from data\nicon: brain\naccent: #10b981\norder: 2\n---\nModels that learn.\n");
    write("content/ml/01-intro/_lecture.md", b"---\ntitle: Introduction\nlabel: Week 1\nsummary: What learning is.\n---\nThe first lecture.\n");
    write("content/ml/01-intro/01-what.md", b"---\ntitle: What learning is\n---\nA model improves with experience.\n\n:::definition Training set\nThe examples a model learns from.\n:::\n\n## Quiz\n\n### Q1 [tf]\nA model learns from its training set.\n\nanswer: true\n\nExplanation: That is what it is for.\n");
    write("content/os/01-processes/_lecture.md", b"---\ntitle: Processes\nlabel: Week 1\nsummary: What a process is and its states.\nsource: Week1.pdf\n---\nThe first lecture asks what a running program is.\n");
    write(
        "content/os/01-processes/01-states.md",
        "---\ntitle: Process states\nslides: 1\n---\nA process does not simply run from start to finish: most of the time it waits.\n\n:::definition Ready state\nThe process waits only for the CPU.\n:::\n\n![The state diagram on the slide](slide:1)\n\n<svg viewBox=\"0 0 240 60\" role=\"img\" aria-label=\"Ready to running\"><rect x=\"5\" y=\"10\" width=\"90\" height=\"40\" rx=\"6\" fill=\"none\" stroke=\"currentColor\"/><text x=\"50\" y=\"35\" text-anchor=\"middle\" fill=\"currentColor\" font-size=\"13\">Ready</text><rect x=\"145\" y=\"10\" width=\"90\" height=\"40\" rx=\"6\" fill=\"none\" stroke=\"currentColor\"/><text x=\"190\" y=\"35\" text-anchor=\"middle\" fill=\"currentColor\" font-size=\"13\">Running</text></svg>\n\n:::pitfall Waiting is not ready\nA waiting process can't run even when the CPU is free.\n:::\n\n## Key takeaways\n\n- Ready processes wait only for the CPU.\n- Waiting processes wait for an event.\n\n## Quiz\n\n### Q1 [tf]\nA ready process waits for I/O.\n\nanswer: false\n\nExplanation: It waits only for the CPU.\n\n### Q2 [mcq]\nWhich state is the process in while it uses the CPU?\n\n- [x] Running\n- [ ] Ready\n- [ ] Waiting\n\nExplanation: Running means on the CPU.\n".as_bytes(),
    );
    write("content/os/01-processes/02-scheduling.md", b"---\ntitle: Scheduling\n---\nThe scheduler picks the next ready process.\n\n:::definition Scheduler\nThe part of the OS that picks which ready process runs next.\n:::\n\n## Key takeaways\n\n- The scheduler only picks among ready processes.\n\n## Quiz\n\n### Q1 [tf]\nThe scheduler picks among waiting processes.\n\nanswer: false\n\nExplanation: Only ready ones can run.\n");
    write("slides/os/Week1-p001.jpg", &slide_jpeg());
    site
}

#[test]
fn studying_the_site_natively() {
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    let site_dir = make_site(docs.path());
    // SAFETY: the only test in this binary, before the app starts.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_STUDY_SITE", &site_dir);
    }
    let mut h = Harness::builder().with_size([1200.0, 1700.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(docs.path().join("Notes")).expect("vault");
    wait(&mut h, "the vault", |st| st.tree_loaded);

    // Study is in the sidebar; the site is read by the app, no server started.
    h.get_by_label("Study").click();
    wait(&mut h, "the site", |st| st.route == Route::Study && st.ui.study.site.is_some());
    assert!(h.query_by_label("Operating Systems").is_some() && h.query_by_label("Machine Learning").is_some());
    shot(&mut h, "study-01-home");

    // A unit, then a lecture: its sub-topics, how far you are.
    h.get_by_label("Operating Systems").click();
    wait(&mut h, "the unit", |st| st.ui.study.view == View::Page(1));
    assert!(h.query_by_label_contains("0 of 2 sub-topics mastered").is_some());
    h.get_by_label("Processes").click();
    wait(&mut h, "the lecture", |st| matches!(st.ui.study.view, View::Page(i) if st.ui.study.site.as_ref().unwrap().pages[i].level == Level::Lecture));
    shot(&mut h, "study-02-lecture");

    // A sub-topic: callouts, the slide, the drawn diagram and the quiz.
    h.get_by_label("Process states").click();
    wait(&mut h, "the sub-topic", |st| matches!(st.ui.study.view, View::Page(i) if st.ui.study.site.as_ref().unwrap().pages[i].title == "Process states"));
    // The slide is read from disk and the diagram was drawn on load: give them a moment.
    for _ in 0..30 {
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(h.query_by_label_contains("Quiz: 0 of 2 right").is_some());
    shot(&mut h, "study-03-topic");

    // Answering both questions right masters it, and is kept.
    h.get_by_label("False").click();
    h.run_steps(2);
    h.get_all_by_label("Check").next().expect("Check").click();
    h.run_steps(2);
    h.get_by_label("Running").click();
    h.run_steps(2);
    h.get_all_by_label("Check").next().expect("Check").click();
    h.run_steps(4);
    assert!(h.query_by_label_contains("Quiz: 2 of 2 right · Mastered").is_some());
    h.get_by_label_contains("Mark as read").click();
    h.run_steps(3);
    shot(&mut h, "study-04-mastered");
    let saved = std::fs::read_to_string(home.path().join("study-progress.json")).unwrap();
    assert!(saved.contains("01-states.md#0\": true") && saved.contains("01-states.md#1\": true") && saved.contains("\"read\""), "{saved}");

    // Next (under the quiz): the following sub-topic.
    h.set_size(egui::vec2(1200.0, 2400.0));
    h.run_steps(3);
    h.get_by_label_contains("Scheduling  ").click();
    wait(&mut h, "the next sub-topic", |st| matches!(st.ui.study.view, View::Page(i) if st.ui.study.site.as_ref().unwrap().pages[i].title == "Scheduling"));
    h.get_by_label("True").click();
    h.run_steps(2);
    h.get_all_by_label("Check").next().expect("Check").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("Quiz: 0 of 1 right").is_some(), "a wrong answer");
    h.set_size(egui::vec2(1200.0, 820.0));

    // Practice the missed question.
    h.state_mut().state.ui.study.practice = note_app::ui::study::PracticeSetup { scope: 0, missed: true, count: 10 };
    h.state_mut().state.ui.study.go(View::Practice(1));
    h.run_steps(4);
    assert!(h.query_by_label("0 of 1 checked · 0 right").is_some());
    assert!(h.state().state.ui.study.shown_text().contains("The scheduler picks among waiting processes"));
    shot(&mut h, "study-05-practice");

    // Flashcards: the defined terms; turning a card shows its meaning.
    h.state_mut().state.ui.study.go(View::Cards);
    h.run_steps(4);
    assert!(h.query_by_label_contains("1 of 3").is_some());
    h.get_by_label("Click to see what it means").click();
    h.run_steps(3);
    shot(&mut h, "study-06-cards");
    h.get_by_label_contains("Got it").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("2 of 3 · 1 known").is_some());

    // The glossary, filtered.
    h.state_mut().state.ui.study.go(View::Glossary);
    h.state_mut().state.ui.study.filter = "cpu".into();
    h.run_steps(4);
    assert!(h.query_by_label("Ready state").is_some() && h.query_by_label("Training set").is_none());
    shot(&mut h, "study-07-glossary");

    // Search.
    h.state_mut().state.ui.study.go(View::Search);
    h.state_mut().state.ui.study.query = "ready process".into();
    h.run_steps(4);
    assert!(h.query_by_label("2 sub-topics").is_some());
    shot(&mut h, "study-08-search");

    // A lecture's cheat sheet: its sub-topics' key takeaways.
    let lecture = h.state().state.ui.study.site.as_ref().unwrap().pages.iter().position(|p| p.title == "Processes").unwrap();
    h.state_mut().state.ui.study.go(View::Cheatsheet(lecture));
    h.run_steps(4);
    shot(&mut h, "study-09-cheatsheet");
    let sheet = h.state().state.ui.study.shown_text();
    assert!(sheet.contains("Process states") && sheet.contains("The scheduler only picks among ready processes"), "{sheet}");

    // Progress.
    h.state_mut().state.ui.study.go(View::Progress);
    h.run_steps(4);
    assert!(h.query_by_label_contains("1 of 3 sub-topics mastered · 1 read · 2 of 3 answers right").is_some());
    shot(&mut h, "study-10-progress");

    // Back home: where you left off.
    h.state_mut().state.ui.study.go(View::Page(0));
    h.run_steps(4);
    assert!(h.query_by_label("Continue where you left off").is_some());
    h.state_mut().state.shutdown();
}
