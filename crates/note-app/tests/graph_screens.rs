//! Drives the Graph view (with the built-in server) headlessly: seeds a workspace with pages,
//! sub-pages and `[[links]]`, checks hover, filter, switches, clicks and drags, saves
//! screenshots, and times a ~300-page graph. `cargo test -p note-app --test graph_screens --
//! --nocapture`; set `NOTES_SCREENS` to choose where the PNGs go.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::prefs::ServerChoice;
use note_core::api::{AuthResponse, CreatePage, CreateWorkspace, DailyNote, Id, Me, OpenDailyNote, Page, PageLink, PageTree, SignupRequest, Workspace};
use note_core::doc::{NewBlock, Placement, ROOT};
use note_core::graph::{ForceLayout, build_graph};
use note_core::rich::{Marks, RichText};

type H<'a> = Harness<'a, NotesApp>;

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"))
}

fn shot(h: &mut H<'_>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.run_steps(2);
    let img = h.render().expect("render");
    let path = dir.join(format!("{name}.png"));
    img.save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn wait(h: &mut H<'_>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
    }
    h.run_steps(2);
}

fn st<'s>(h: &'s H<'_>) -> &'s State {
    &h.state().state
}

/// Steps until the graph has `edges` edges and its layout and camera are at rest.
fn settle(h: &mut H<'_>, edges: usize) {
    wait(h, "the graph's links", |st| st.ui.graph.data().edges.len() == edges);
    let start = Instant::now();
    while st(h).ui.graph.is_moving() {
        h.step();
        assert!(start.elapsed() < Duration::from_secs(60), "the layout never settles");
    }
    h.run_steps(2);
}

fn create_page(h: &H<'_>, ws: Id, title: &str, icon: Option<&str>, parent: Option<Id>) -> Id {
    let st = st(h);
    let req = CreatePage { workspace_id: ws, parent_id: parent, title: title.into(), icon: icon.map(Into::into), add_block: parent.is_some(), ..Default::default() };
    let page: Page = st.net.rt.block_on(st.net.api.post("/api/pages", &req)).expect("create page");
    page.id
}

fn server_links(h: &H<'_>, ws: Id) -> Vec<PageLink> {
    let st = st(h);
    st.net.rt.block_on(st.net.api.get(&format!("/api/workspaces/{ws}/links"))).expect("links")
}

/// Opens `source` in the editor and adds a paragraph linking to each of `targets`.
fn add_links(h: &mut H<'_>, source: Id, targets: &[(Id, &str)]) {
    h.state_mut().state.open_page(source);
    wait(h, "the page to sync", |st| st.editor.as_ref().is_some_and(|e| e.page_id == source && e.synced));
    let st = &mut h.state_mut().state;
    let ed = st.editor.as_mut().unwrap();
    {
        let mut segments = vec![("See ".to_owned(), Marks::default())];
        for (k, (id, title)) in targets.iter().enumerate() {
            if k > 0 {
                segments.push((", ".into(), Marks::default()));
            }
            segments.push(((*title).to_owned(), Marks { page: Some(id.to_string()), ..Default::default() }));
        }
        let doc = ed.session.blocks.clone();
        let mut txn = ed.session.txn();
        doc.insert(&mut txn, &NewBlock::paragraph(RichText::from_segments(segments)), &Placement::End(ROOT.into()));
    }
    ed.mark_dirty();
    ed.flush(&st.net);
    h.run_steps(2);
}

/// Waits until the server derived `n` links in the workspace.
fn wait_for_links(h: &mut H<'_>, ws: Id, n: usize) {
    let start = Instant::now();
    while server_links(h, ws).len() < n {
        h.step();
        std::thread::sleep(Duration::from_millis(50));
        assert!(start.elapsed() < Duration::from_secs(60), "the server never derived {n} links");
    }
}

fn new_workspace(h: &mut H<'_>, name: &str) -> Id {
    let st = st(h);
    let w: Workspace = st.net.rt.block_on(st.net.api.post("/api/workspaces", &CreateWorkspace { name: name.into(), icon: None })).expect("workspace");
    let list: Vec<Workspace> = st.net.rt.block_on(st.net.api.get("/api/workspaces")).expect("workspaces");
    let st = &mut h.state_mut().state;
    st.workspaces = list;
    st.switch_workspace(w.id);
    wait(h, "the new workspace", |st| st.tree_loaded && st.workspace == Some(w.id));
    w.id
}

fn set_dark(h: &mut H<'_>, dark: bool) {
    let st = &mut h.state_mut().state;
    st.prefs.theme = if dark { note_app::theme::ThemePref::Dark } else { note_app::theme::ThemePref::Light };
    st.apply_theme();
    h.run_steps(3);
}

/// How long turning the last frame into triangles takes.
fn tessellation(h: &mut H<'_>) -> Duration {
    h.run_steps(2);
    let shapes = h.output().shapes.clone();
    let ppp = h.ctx.pixels_per_point();
    let ctx = h.ctx.clone();
    timed(|| {
        ctx.tessellate(shapes.clone(), ppp);
    })
}

fn timed(mut f: impl FnMut()) -> Duration {
    let start = Instant::now();
    f();
    start.elapsed()
}

#[test]
fn graph_walkthrough() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1280.0, 820.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));

    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.prefs.theme = note_app::theme::ThemePref::Light;
        st.start_local().expect("local server");
        let api = st.net.api.clone();
        let req = SignupRequest { email: "graph@example.com".into(), password: "correct horse".into(), name: "Choi".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
        api.set_token(Some(auth.token));
        st.prefs.server = ServerChoice::Local;
        let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
        st.signed_in(me);
    }
    wait(&mut h, "the getting-started page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    let ws = st(&h).workspace.unwrap();

    // ~15 pages, a few with sub-pages, today's daily note, and links between them.
    let projects = create_page(&h, ws, "Projects", Some("🚀"), None);
    let website = create_page(&h, ws, "Website redesign", None, Some(projects));
    let app = create_page(&h, ws, "Mobile app", None, Some(projects));
    let q4 = create_page(&h, ws, "Q4 planning", None, Some(projects));
    let reading = create_page(&h, ws, "Reading list", Some("📚"), None);
    let deep = create_page(&h, ws, "Deep Work", None, Some(reading));
    let habits = create_page(&h, ws, "Atomic Habits", None, Some(reading));
    let recipes = create_page(&h, ws, "Recipes", Some("🍳"), None);
    let stew = create_page(&h, ws, "Kimchi stew", None, Some(recipes));
    let _pasta = create_page(&h, ws, "Pasta night", None, Some(recipes));
    let journal = create_page(&h, ws, "Journal", None, None);
    let ideas = create_page(&h, ws, "Ideas", Some("💡"), None);
    let meetings = create_page(&h, ws, "Meeting notes", None, None);
    let team = create_page(&h, ws, "Team", None, None);
    let roadmap = create_page(&h, ws, "Roadmap", None, None);
    let inbox = create_page(&h, ws, "Inbox", None, None);
    let daily: DailyNote = {
        let st = st(&h);
        let body = OpenDailyNote { date: chrono::NaiveDate::from_ymd_opt(2026, 10, 14).unwrap() };
        st.net.rt.block_on(st.net.api.post(&format!("/api/workspaces/{ws}/daily-notes"), &body)).expect("daily note")
    };
    h.state_mut().state.load_tree(false);
    add_links(&mut h, roadmap, &[(website, "Website redesign"), (app, "Mobile app"), (q4, "Q4 planning"), (team, "Team")]);
    add_links(&mut h, meetings, &[(team, "Team"), (roadmap, "Roadmap"), (q4, "Q4 planning")]);
    add_links(&mut h, ideas, &[(app, "Mobile app"), (reading, "Reading list"), (deep, "Deep Work")]);
    add_links(&mut h, journal, &[(habits, "Atomic Habits"), (deep, "Deep Work"), (recipes, "Recipes"), (stew, "Kimchi stew")]);
    add_links(&mut h, daily.page_id, &[(meetings, "Meeting notes"), (ideas, "Ideas"), (journal, "Journal")]);
    wait_for_links(&mut h, ws, 17);

    // Come from the Roadmap page (it gets the accent ring), then open the graph.
    h.state_mut().state.open_page(roadmap);
    wait(&mut h, "the roadmap", |st| st.editor.as_ref().is_some_and(|e| e.page_id == roadmap && e.synced));
    h.state_mut().state.navigate(Route::Graph);
    wait(&mut h, "the tree", |st| st.pages.len() >= 19);
    // 17 links + 7 sub-page edges + the daily note under its root.
    settle(&mut h, 25);
    let live = st(&h).pages.values().filter(|p| p.is_live()).count();
    assert_eq!(st(&h).ui.graph.data().nodes.len(), live, "every live page is a node");
    shot(&mut h, "graph-01-light");

    // Hover lights up the node and its neighbours.
    let at = st(&h).ui.graph.screen_pos(roadmap).expect("roadmap on screen");
    h.hover_at(at);
    h.run_steps(3);
    shot(&mut h, "graph-02-hover");
    h.remove_cursor();

    // The filter dims what doesn't match.
    h.state_mut().state.ui.graph.filter = "re".into();
    h.run_steps(3);
    shot(&mut h, "graph-03-filter");
    h.state_mut().state.ui.graph.filter.clear();

    // Without sub-page edges and orphans.
    h.get_by_label("Show sub-page edges").click();
    h.run_steps(2);
    h.get_by_label("Hide orphans").click();
    settle(&mut h, 17);
    let shown = st(&h).ui.graph.data().nodes.len();
    assert!(shown < live, "orphans are hidden ({shown} of {live})");
    shot(&mut h, "graph-04-links-only");
    h.get_by_label("Show sub-page edges").click();
    h.run_steps(2);
    h.get_by_label("Hide orphans").click();
    settle(&mut h, 25);

    // Dragging a node holds it at the pointer; letting go hands it back to the layout.
    let from = st(&h).ui.graph.screen_pos(team).expect("team on screen");
    let to = from + egui::vec2(90.0, 60.0);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for k in 1..=6 {
        h.hover_at(from + (to - from) * (k as f32 / 6.0));
        h.step();
    }
    h.run_steps(20);
    let held = st(&h).ui.graph.screen_pos(team).unwrap();
    assert!(held.distance(to) < 2.0, "the dragged node follows the pointer: {held:?} vs {to:?}");
    shot(&mut h, "graph-05-drag");
    h.drop_at(to);
    h.step();
    assert!(st(&h).ui.graph.is_moving(), "the layout settles after a drag");
    settle(&mut h, 25);
    assert_eq!(st(&h).route, Route::Graph, "a drag doesn't open the page");

    // Scrolling zooms in around the pointer.
    let (a, b) = (st(&h).ui.graph.screen_pos(team).unwrap(), st(&h).ui.graph.screen_pos(meetings).unwrap());
    h.hover_at(a);
    h.step();
    h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 100.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE });
    h.run_steps(40);
    let (a2, b2) = (st(&h).ui.graph.screen_pos(team).unwrap(), st(&h).ui.graph.screen_pos(meetings).unwrap());
    assert!(a2.distance(a) < 1.0, "the node under the pointer stays put: {a:?} → {a2:?}");
    assert!(a2.distance(b2) > a.distance(b) * 1.4, "zoomed in: {} → {}", a.distance(b), a2.distance(b2));
    h.remove_cursor();
    h.get_by_label("Fit to view").click();
    settle(&mut h, 25);

    // Dark mode, with a hover.
    set_dark(&mut h, true);
    shot(&mut h, "graph-06-dark");
    let at = st(&h).ui.graph.screen_pos(journal).unwrap();
    h.hover_at(at);
    h.run_steps(3);
    shot(&mut h, "graph-07-dark-hover");
    h.remove_cursor();
    set_dark(&mut h, false);

    // Another accent colours the highlights.
    h.state_mut().state.prefs.accent = note_app::theme::Accent::Blue;
    h.state_mut().state.apply_theme();
    let at = st(&h).ui.graph.screen_pos(meetings).unwrap();
    h.hover_at(at);
    h.run_steps(3);
    shot(&mut h, "graph-07b-blue-hover");
    h.remove_cursor();
    h.state_mut().state.prefs.accent = note_app::theme::Accent::Neutral;
    h.state_mut().state.apply_theme();

    // A narrow window.
    h.set_size(egui::vec2(800.0, 700.0));
    h.run_steps(3);
    h.get_by_label("Fit to view").click();
    settle(&mut h, 25);
    shot(&mut h, "graph-08-narrow");
    set_dark(&mut h, true);
    shot(&mut h, "graph-09-narrow-dark");
    set_dark(&mut h, false);
    // The smallest window the app allows.
    h.set_size(egui::vec2(640.0, 420.0));
    h.run_steps(3);
    h.get_by_label("Fit to view").click();
    settle(&mut h, 25);
    shot(&mut h, "graph-09b-smallest");
    h.set_size(egui::vec2(1280.0, 820.0));
    h.run_steps(3);
    h.get_by_label("Fit to view").click();
    settle(&mut h, 25);

    // A press alone holds nothing (the layout stays at rest); released in place, it is a
    // click that opens the page.
    let at = st(&h).ui.graph.screen_pos(ideas).unwrap();
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.run_steps(3);
    assert!(!st(&h).ui.graph.is_moving(), "a press doesn't pin the node");
    h.drop_at(at);
    h.run_steps(2);
    assert_eq!(st(&h).route, Route::Page(ideas), "a click opens the page");

    // A link made elsewhere reaches the graph through the server's notice (invalidate).
    add_links(&mut h, ideas, &[(inbox, "Inbox")]);
    wait_for_links(&mut h, ws, 18);
    h.state_mut().state.navigate(Route::Graph);
    settle(&mut h, 26);
    shot(&mut h, "graph-10-new-link");

    // A fresh workspace: one page and no links, then nothing at all with orphans hidden.
    new_workspace(&mut h, "Empty");
    wait(&mut h, "its first page", |st| !st.pages.is_empty());
    h.state_mut().state.navigate(Route::Graph);
    wait(&mut h, "the lone page", |st| st.ui.graph.data().nodes.len() == 1);
    settle(&mut h, 0);
    shot(&mut h, "graph-11-no-links");
    h.get_by_label("Hide orphans").click();
    h.run_steps(5);
    assert!(st(&h).ui.graph.data().nodes.is_empty());
    shot(&mut h, "graph-12-empty");
    h.get_by_label("Hide orphans").click();
    h.run_steps(2);

    stress(&mut h);
    h.state_mut().state.shutdown();
}

/// ~300 pages (30 sections of 9 sub-pages) with hubs linking across them: times frames,
/// the layout step and tessellation.
fn stress(h: &mut H<'_>) {
    let ws = new_workspace(h, "Stress");
    let mut pages: Vec<(Id, String)> = Vec::new();
    for s in 0..30 {
        let title = format!("Section {s}");
        let root = create_page(h, ws, &title, None, None);
        pages.push((root, title));
        for k in 0..9 {
            let title = format!("Note {s}.{k}");
            pages.push((create_page(h, ws, &title, None, Some(root)), title));
        }
    }
    h.state_mut().state.load_tree(false);
    // Twelve hubs, each linking to 25 pages spread over the workspace.
    let mut expected = 0;
    for hub in 0..12 {
        let source = pages[hub * 25 + 1].0;
        let targets: Vec<(Id, &str)> = (0..25).map(|k| (hub * 25 + 1 + k * 11 + 7) % pages.len()).map(|i| (pages[i].0, pages[i].1.as_str())).filter(|(id, _)| *id != source).collect();
        expected += targets.len();
        add_links(h, source, &targets);
    }
    wait_for_links(h, ws, expected);
    h.state_mut().state.navigate(Route::Home);
    wait(h, "every page", |st| st.pages.len() > 300);

    // Baseline: the same window without the graph (the sidebar lists 300 pages).
    h.run_steps(5);
    let base = timed(|| h.run_steps(60)) / 60;

    h.state_mut().state.navigate(Route::Graph);
    wait(h, "the graph's links", |st| st.ui.graph.data().edges.len() >= expected);
    let mut frames = Vec::new();
    while st(h).ui.graph.is_moving() && frames.len() < 400 {
        frames.push(timed(|| h.step()));
    }
    assert!(frames.len() > 100, "the layout animates ({} frames)", frames.len());
    frames.sort();
    let avg = frames.iter().sum::<Duration>() / frames.len() as u32;
    let median = frames[frames.len() / 2];
    let worst = frames[frames.len() - 1];
    settle(h, st(h).ui.graph.data().edges.len());

    // The layout step alone, on the same graph.
    let (all_pages, links) = {
        let st = st(h);
        let tree: PageTree = st.net.rt.block_on(st.net.api.get(&format!("/api/workspaces/{ws}/pages"))).expect("tree");
        (tree.pages, server_links(h, ws))
    };
    let data = build_graph(&all_pages, &links, true, false);
    let mut layout = ForceLayout::new();
    layout.sync(&data);
    let mut ticks = 0u32;
    let stepping = timed(|| {
        while layout.step() {
            ticks += 1;
        }
    }) / ticks.max(1);

    let tess = tessellation(h);
    shot(h, "graph-13-300-pages");
    let centre = st(h).ui.graph.screen_pos(pages[1].0).unwrap();
    h.hover_at(centre);
    h.run_steps(3);
    shot(h, "graph-14-300-hover");
    h.remove_cursor();

    // Zoomed in until the labels show: a still frame draws them all.
    for _ in 0..2 {
        h.get_by_label("Zoom in").click();
        h.step();
    }
    settle(h, st(h).ui.graph.data().edges.len());
    let mut labelled: Vec<Duration> = (0..30).map(|_| timed(|| h.step())).collect();
    labelled.sort();
    let labelled = labelled[labelled.len() / 2];
    let labelled_tess = tessellation(h);
    shot(h, "graph-15-300-labels");

    println!(
        "graph of {} nodes, {} edges: {} settling frames, median {median:?}, avg {avg:?}, worst {worst:?}; baseline frame {base:?}; \
         layout step {stepping:?}; tessellation {tess:?}; with labels: frame {labelled:?}, tessellation {labelled_tess:?}",
        data.nodes.len(),
        data.edges.len(),
        frames.len(),
    );
    // Generous bounds (the machine may be busy): the real numbers are printed above.
    assert!(stepping < Duration::from_millis(8), "a layout step of ~300 nodes stays fast: {stepping:?}");
    assert!(median < Duration::from_millis(16), "a settling frame of ~300 nodes fits a 60 fps budget: {median:?}");
    assert!(labelled < Duration::from_millis(16), "a frame of ~300 labelled nodes fits a 60 fps budget: {labelled:?}");
}
