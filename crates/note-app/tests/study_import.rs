//! Importing the study site from the Import dialog: only its lessons and the slides they
//! show are read, its SVG diagrams become pictures, and the pages come in its look (coloured
//! boxes, quizzes) with the app switched to the Sharp style. Saves screenshots:
//! `cargo test -p note-app --test study_import -- --nocapture` (`NOTES_SCREENS` picks the
//! folder).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::accesskit::Role as A11yRole;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::theme::{Accent, Style};
use note_app::ui::images::ImageState;
use note_app::ui::import::{self, Stage};
use note_core::doc::BlockType;
use note_core::import::ImportSource;

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("study-import"))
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
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
    }
    h.run_steps(4);
}

fn stage(st: &State) -> Option<&Stage> {
    st.ui.import.as_ref().map(|d| &d.stage)
}

/// A JPEG the size of a slide, plain grey.
fn slide_jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(640, 360, image::Rgb([228, 232, 240]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

/// A small study site: one unit, one lecture, two sub-topics, slides, and the parts of the
/// site that must not be imported.
fn make_site(dir: &Path) -> PathBuf {
    let site = dir.join("study-site");
    let write = |rel: &str, data: &[u8]| {
        let p = site.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    };
    write("serve.py", b"print('serve')");
    write("README.md", b"# Study Hub\nThe site's own readme, not a lesson.");
    write("web/node_modules/pkg/README.md", b"# A package");
    write("voice/models/model.bin", b"weights");
    write("content/ethics/_unit.md", b"---\ntitle: Data Ethics\ntagline: Human-in-the-loop data analytics\naccent: #8b5cf6\nicon: scale\norder: 1\n---\nThis unit treats data analysis as **work done by people, for people**.\n");
    write("content/ethics/02-ethics-1/_lecture.md", b"---\ntitle: Ethics 1 - Challenges and frameworks\nlabel: Week 2\nsummary: Attitudes, stakeholders and the three frameworks.\nsource: 2026-02-Ethics.pdf\n---\nThe first Ethics lecture asks how a data analyst should think about the human side of data work.\n");
    write(
        "content/ethics/02-ethics-1/01-course-map.md",
        "---\ntitle: The course map and stakeholders\nslides: 15-17\nsummary: How the Open Learner Model organises every topic.\n---\nBefore it turns to ethical theory, the lecture sets up two habits the rest of the unit relies on.\n\n## The Open Learner Model\n\n:::definition Open Learner Model (OLM)\nThe unit's spreadsheet of all the topics of the course, so that you can track your learning yourself.\n:::\n\n![The OLM hierarchy: six first-level topics](slide:16)\n\n<svg viewBox=\"0 0 300 80\" role=\"img\" aria-label=\"A box labelled people, an arrow, and a box labelled data\"><rect x=\"10\" y=\"10\" width=\"110\" height=\"50\" rx=\"8\" fill=\"none\" stroke=\"currentColor\"/><text x=\"65\" y=\"40\" text-anchor=\"middle\" fill=\"currentColor\" font-size=\"14\">People</text><rect x=\"180\" y=\"10\" width=\"110\" height=\"50\" rx=\"8\" fill=\"none\" stroke=\"currentColor\"/><text x=\"235\" y=\"40\" text-anchor=\"middle\" fill=\"currentColor\" font-size=\"14\">Data</text></svg>\n\n:::pitfall Attitudes are not optional extras\nIt is tempting to see the attitudes as soft skills next to the real technical work.\n:::\n\n## Key takeaways\n\n- The OLM holds every topic of the course in a hierarchy.\n- Stakeholder analysis helps you avoid ethical blindness.\n\n## Quiz\n\n### Q1 [mcq]\nWhich region of the spreadsheet holds the target mastery?\n\n- [ ] The topic-to-activity mapping\n- [x] The rating for assumed and target mastery\n- [ ] The classification of component types\n\nExplanation: The red region has one column for the start and one for the end of semester.\n\n### Q2 [fill]\nWhat does the lecture warn stakeholder analysis helps avoid? (two words)\n\nanswer: ethical blindness\n\nExplanation: Overlooking the people a decision affects is ethical blindness.\n".as_bytes(),
    );
    write("content/ethics/02-ethics-1/02-netflix.md", b"---\ntitle: Personalised artwork at Netflix\nslides: 26\nsummary: Is it OK, and whom does it serve?\n---\nA case study.\n\n## Quiz\n\n### Q1 [tf]\nNetflix recorded race.\n\nanswer: false\n\nExplanation: It never recorded race.\n");
    let jpeg = slide_jpeg();
    write("web/public/assets/slides/ethics/2026_02_Ethics-p016.jpg", &jpeg);
    write("web/public/assets/slides/ethics/2026_02_Ethics-p040.jpg", &jpeg);
    site
}

#[test]
fn imports_the_study_site_in_its_look() {
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe { std::env::set_var("NOTES_HOME", home.path()) };
    let site = make_site(files.path());

    // What's read: the lessons, the slide they show, the diagram drawn; nothing else.
    let (uploads, left_out) = import::collect(std::slice::from_ref(&site)).unwrap();
    let names: Vec<&str> = uploads.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "study-site/content/ethics/02-ethics-1/01-course-map.md",
            "study-site/diagrams/ethics/02-ethics-1/01-course-map-1.png",
            "study-site/content/ethics/02-ethics-1/02-netflix.md",
            "study-site/content/ethics/02-ethics-1/_lecture.md",
            "study-site/content/ethics/_unit.md",
            "study-site/web/public/assets/slides/ethics/2026_02_Ethics-p016.jpg",
        ]
    );
    assert!(left_out.is_empty());
    let lesson = String::from_utf8(uploads[0].1.clone()).unwrap();
    assert!(!lesson.contains("<svg") && lesson.contains("![A box labelled people, an arrow, and a box labelled data](diagram:diagrams/ethics/02-ethics-1/01-course-map-1.png)"));
    assert!(uploads[1].1.starts_with(b"\x89PNG"), "the diagram drawn as a picture");

    let mut h = Harness::builder().with_size([1280.0, 900.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(docs.path().join("Study")).expect("vault");
    wait(&mut h, "the vault", |st| st.tree_loaded);

    // The source, then the preview.
    import::open(&mut h.state_mut().state, None);
    h.run_steps(4);
    assert!(h.query_by_label("Study site").is_some(), "the Study site source");
    import::open_with(&mut h.state_mut().state, None, vec![site]);
    wait(&mut h, "the preview", |st| matches!(stage(st), Some(Stage::Preview(_))));
    {
        let Some(Stage::Preview(pv)) = stage(&h.state().state) else { unreachable!() };
        assert_eq!(pv.summary.source, ImportSource::StudySite);
        assert_eq!((pv.summary.pages, pv.summary.files), (5, 2), "home, unit, lecture, two sub-topics; a slide and a diagram");
    }
    shot(&mut h, "study-01-preview");

    h.get_by_role_and_label(A11yRole::Button, "Import").click();
    h.run_steps(2);
    wait(&mut h, "the import", |st| matches!(stage(st), Some(Stage::Done(_))));
    wait(&mut h, "the pages", |st| st.pages.values().any(|p| p.title == "The course map and stakeholders"));
    {
        let st = &h.state().state;
        assert_eq!((st.prefs.style, st.prefs.accent), (Style::Study, Accent::Indigo), "the study site's look");
    }
    h.get_by_role_and_label(A11yRole::Button, "Done").click();
    h.run_steps(2);

    // The lesson: the unit's colour, the boxes, the slide and the diagram, the quiz.
    let topic = h.state().state.pages.values().find(|p| p.title == "The course map and stakeholders").unwrap().id;
    h.state_mut().state.open_page(topic);
    wait(&mut h, "the lesson", |st| st.route == Route::Page(topic) && st.editor.as_ref().is_some_and(|e| e.synced && !e.rows.is_empty()));
    {
        let ed = h.state().state.editor.as_ref().unwrap();
        let kinds: Vec<BlockType> = ed.rows.iter().map(|r| r.block.kind).collect();
        assert_eq!(kinds.iter().filter(|k| **k == BlockType::Image).count(), 2);
        assert_eq!(kinds.iter().filter(|k| **k == BlockType::Quiz).count(), 2);
        assert!(ed.rows.iter().any(|r| r.block.kind == BlockType::Callout && r.block.props.color == "indigo"));
    }
    let assets: Vec<String> = h.state().state.editor.as_ref().unwrap().rows.iter().filter(|r| r.block.kind == BlockType::Image).map(|r| r.block.props.asset.clone()).collect();
    let start = Instant::now();
    while !assets.iter().all(|a| matches!(h.state_mut().state.ui.images.get(a), ImageState::Ready(_))) {
        h.step();
        std::thread::sleep(Duration::from_millis(15));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for the pictures");
    }
    h.run_steps(6);
    {
        let ed = h.state().state.editor.as_ref().unwrap();
        let texts: Vec<&str> = ed.rows.iter().take(2).map(|r| r.block.text.as_str()).collect();
        assert_eq!(texts, ["WEEK 2 · SUB-TOPIC 1 OF 2", "~1 min read · 2 quiz questions · Slides 15-17"]);
    }
    assert!(h.query_by_label("Q1").is_some() && h.query_by_label("Short answer").is_some(), "the quiz cards");
    shot(&mut h, "study-02-lesson");
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.scroll_to = ed.rows.iter().find(|r| r.block.kind == BlockType::Image).map(|r| r.block.id.clone());
    }
    h.run_steps(6);
    shot(&mut h, "study-03-pictures");
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.scroll_to = ed.rows.iter().find(|r| r.block.text.as_str() == "KEY TAKEAWAYS").map(|r| r.block.id.clone());
    }
    h.run_steps(6);
    shot(&mut h, "study-04-takeaways-quiz");

    // The lecture lists its sub-topics; the home page its units.
    let lecture = h.state().state.pages.values().find(|p| p.title == "Ethics 1 - Challenges and frameworks").unwrap().id;
    h.state_mut().state.open_page(lecture);
    wait(&mut h, "the lecture", |st| st.route == Route::Page(lecture) && st.editor.as_ref().is_some_and(|e| e.synced && !e.rows.is_empty()));
    shot(&mut h, "study-05-lecture");
    h.state_mut().state.shutdown();
}
