//! A page hosted on the Wi-Fi: Kim hosts a page of her vault, a browser reads it, Lee joins it
//! from the start screen of another Notes, edits it, is made a viewer, and is sent back when
//! Kim stops hosting. Saves screenshots:
//! `cargo test -p note-app --test host_screens -- --nocapture` (`NOTES_SCREENS` picks the folder).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Phase, Route, State};
use note_app::prefs::ServerChoice;
use note_app::ui::host::HostDialog;
use note_app::ui::settings::Section;
use note_app::ui::welcome::Welcome;
use note_core::api::{Id, ShareRole};

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("host-screens"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().state.toasts.clear();
    h.remove_cursor();
    h.run_steps(3);
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// Steps both apps until `cond` holds.
fn wait(a: &mut Harness<'_, NotesApp>, b: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State, &State) -> bool) {
    let start = Instant::now();
    while !cond(&a.state().state, &b.state().state) {
        a.step();
        b.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    a.run_steps(3);
    b.run_steps(3);
}

fn page_named(st: &State, title: &str) -> Option<Id> {
    st.pages.values().find(|p| p.title == title && p.deleted_at.is_none()).map(|p| p.id)
}

fn body(st: &State) -> String {
    st.editor.as_ref().map(|e| e.rows.iter().map(|r| r.block.text.as_str().to_owned()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

fn get(st: &State, url: &str) -> (u16, String) {
    st.net.rt.block_on(async {
        let res = reqwest::get(url).await.expect("request");
        (res.status().as_u16(), res.text().await.unwrap_or_default())
    })
}

#[test]
fn host_a_page_on_wifi() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary. The dialog shows this address in its link; the
    // server listens on every network, so Lee reaches it at 127.0.0.1.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
        std::env::set_var("NOTES_LAN_IP", "192.168.0.12");
        // A vault's one person is named after the computer's user.
        std::env::set_var("USER", "kim");
    }
    let vault = home.path().join("Kim");
    std::fs::create_dir_all(vault.join("Kyoto trip")).unwrap();
    std::fs::write(vault.join("Kyoto trip.md"), "Four days in October.\n\n- [ ] Book the ryokan\n- [x] Rail passes\n").unwrap();
    std::fs::write(vault.join("Kyoto trip").join("Day 1.md"), "Fushimi Inari at dawn, then Gion.\n").unwrap();
    std::fs::write(vault.join("Diary.md"), "Nobody else reads this.\n").unwrap();
    let lees = home.path().join("Lee");
    std::fs::create_dir_all(&lees).unwrap();
    std::fs::write(lees.join("Recipes.md"), "Okonomiyaki: cabbage, flour, dashi.\n").unwrap();

    let build = || Harness::builder().with_size([1100.0, 720.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    let mut a = build();
    let mut b = build();

    // Kim opens her vault and the trip page.
    a.state_mut().state.open_vault(vault.clone()).expect("vault");
    wait(&mut a, &mut b, "Kim's vault", |a, _| a.tree_loaded && page_named(a, "Day 1").is_some());
    let trip = page_named(&a.state().state, "Kyoto trip").unwrap();
    a.state_mut().state.open_page(trip);
    wait(&mut a, &mut b, "the trip page", |a, _| a.editor.as_ref().is_some_and(|e| e.page_id == trip && e.synced));
    assert!(a.state().state.can_host(trip), "a vault's page can be hosted");

    // The dialog, before hosting: people from Notes may edit.
    let dialog = HostDialog::new(&a.state().state, trip);
    a.state_mut().state.ui.host = Some(dialog);
    a.run_steps(3);
    a.get_by_label("Can edit").click();
    a.run_steps(2);
    shot(&mut a, "host-01-dialog");
    a.get_by_label("Start hosting").click();
    wait(&mut a, &mut b, "the page hosted", |a, _| a.hosting.contains_key(&trip));
    let (port, key) = {
        let hosted = &a.state().state.hosting[&trip];
        assert_eq!(hosted.role(), ShareRole::Editor);
        assert_eq!(hosted.link("192.168.0.12".parse().unwrap()), format!("http://192.168.0.12:{}/p/{}", hosted.addr.port(), hosted.key()));
        (hosted.addr.port(), hosted.key().to_owned())
    };
    assert!(a.query_by_label(&format!("http://192.168.0.12:{port}/p/{key}")).is_some(), "the link in the dialog");
    shot(&mut a, "host-02-hosted");

    // A browser on the network reads the page and what's inside it, and nothing else.
    let link = format!("http://127.0.0.1:{port}/p/{key}");
    let (status, html) = get(&a.state().state, &link);
    assert_eq!(status, 200);
    assert!(html.contains("Kyoto trip") && html.contains("Book the ryokan") && html.contains("Day 1"), "the page in a browser: {html}");
    assert!(!html.contains("Diary"), "nothing else of the vault");
    std::fs::write(screens_dir().join("host-browser.html"), &html).unwrap();
    assert_eq!(get(&a.state().state, &format!("http://127.0.0.1:{port}/p/wrong-key")).0, 410, "a wrong link opens nothing");

    // Lee, in a vault of their own, chooses Join a hosted page… and pastes the link.
    b.state_mut().state.open_vault(lees.clone()).expect("Lee's vault");
    wait(&mut a, &mut b, "Lee's vault", |_, b| b.tree_loaded && page_named(b, "Recipes").is_some());
    b.state_mut().state.close_vault();
    b.state_mut().state.phase = Phase::Welcome(Box::new(Welcome::connect()));
    b.run_steps(3);
    b.event(egui::Event::Text(link.clone()));
    b.run_steps(2);
    b.get_by_label("Continue").click();
    wait(&mut a, &mut b, "the join form", |_, b| matches!(&b.phase, Phase::Welcome(_)) && b.net.api.base() == format!("http://127.0.0.1:{port}"));
    let start = Instant::now();
    while b.query_by_label("Join").is_none() {
        a.step();
        b.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "the join form");
    }
    // The name field starts with the computer's user name: Lee types theirs over it.
    b.run_steps(2);
    let field = b.get_by_role(egui::accesskit::Role::TextInput);
    field.focus();
    b.run_steps(1);
    b.event(egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND });
    b.event(egui::Event::Text("Lee".into()));
    b.run_steps(2);
    shot(&mut b, "host-03-join");
    b.get_by_label("Join").click();
    wait(&mut a, &mut b, "Lee in the hosted page", |_, b| b.is_guest() && b.tree_loaded && page_named(b, "Kyoto trip").is_some());
    {
        let st = &b.state().state;
        assert!(matches!(&st.prefs.server, ServerChoice::Guest { url, title, host, .. } if *url == format!("http://127.0.0.1:{port}") && title == "Kyoto trip" && host == "Kim"));
        assert!(page_named(st, "Day 1").is_some(), "the pages inside");
        assert!(page_named(st, "Diary").is_none(), "nothing else of Kim's vault");
        assert_eq!(st.me.as_ref().unwrap().name, "Lee");
    }
    b.state_mut().state.open_page(trip);
    wait(&mut a, &mut b, "the page open at Lee", |_, b| b.editor.as_ref().is_some_and(|e| e.page_id == trip && e.synced && e.can_edit()));
    wait(&mut a, &mut b, "Lee listed in Kim's dialog", |a, _| a.hosting[&trip].guests() == vec!["Lee".to_owned()]);
    // A guest's Notes has the page and nothing of its own: no search, utilities or sharing.
    for gone in ["Search", "Calendar", "Share"] {
        assert!(b.query_by_label(gone).is_none(), "{gone} isn't shown to a guest");
    }
    assert!(b.query_by_label("Leave").is_some(), "the guest can leave");
    shot(&mut b, "host-04-guest");
    shot(&mut a, "host-05-who");
    // Lee's settings: the hosted page in place of the server and account, and leaving it.
    b.state_mut().state.navigate(Route::Settings);
    b.state_mut().state.ui.settings.section = Section::Server;
    b.run_steps(4);
    for gone in ["General", "Members", "Invites", "Profile"] {
        assert!(b.query_by_label(gone).is_none(), "no {gone} section for a guest");
    }
    assert!(b.query_all_by_label("Hosted page").next().is_some());
    shot(&mut b, "host-07-guest-settings");
    b.state_mut().state.open_page(trip);
    wait(&mut a, &mut b, "the page open again at Lee", |_, b| b.editor.as_ref().is_some_and(|e| e.page_id == trip && e.synced));

    // Lee writes; Kim sees it, and it reaches her file.
    let first = b.state().state.editor.as_ref().unwrap().rows[0].block.id.clone();
    b.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((note_core::doc::TextTarget::block(&first), note_app::editor::CursorReq::End));
    b.run_steps(3);
    for c in " Lee joins on day 2.".chars() {
        b.event(egui::Event::Text(c.to_string()));
        b.step();
        a.step();
    }
    wait(&mut a, &mut b, "Lee's words at Kim", |a, _| body(a).contains("Lee joins on day 2."));
    let file = vault.join("Kyoto trip.md");
    let start = Instant::now();
    while !std::fs::read_to_string(&file).unwrap_or_default().contains("Lee joins on day 2.") {
        a.step();
        b.step();
        std::thread::sleep(Duration::from_millis(30));
        assert!(start.elapsed() < Duration::from_secs(30), "Lee's words in Kim's file");
    }

    // Kim makes people from Notes viewers: Lee can't write any more.
    a.state_mut().state.set_hosting_role(trip, ShareRole::Viewer);
    wait(&mut a, &mut b, "Lee a viewer", |_, b| b.editor.as_ref().is_some_and(|e| !e.can_edit()));

    // Kim stops hosting: the link opens nothing, and Lee is back on the start screen.
    a.state_mut().state.stop_hosting(trip);
    assert!(a.state().state.ui.host.is_some() && !a.state().state.hosting.contains_key(&trip));
    // Back in Lee's own vault, told why.
    let lees_choice = ServerChoice::Vault { path: lees.to_string_lossy().into_owned() };
    wait(&mut a, &mut b, "Lee sent back", |_, b| b.prefs.server == lees_choice && b.tree_loaded && page_named(b, "Recipes").is_some());
    assert!(page_named(&b.state().state, "Kyoto trip").is_none(), "nothing of the hosted page stays");
    assert!(b.state().state.toasts.iter().any(|t| t.text.contains("isn't hosted any more")), "Lee is told why");
    b.run_steps(3);
    let dir = screens_dir();
    b.remove_cursor();
    let path = dir.join("host-06-stopped.png");
    b.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
    let gone = a.state().state.net.rt.block_on(async { reqwest::get(&link).await.map(|r| r.status().as_u16()) });
    assert!(gone.as_ref().is_err() || gone.as_ref().is_ok_and(|s| *s == 410), "the link opens nothing: {gone:?}");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("hosted.invalid"), "no trace of the guest in the vault");
}
