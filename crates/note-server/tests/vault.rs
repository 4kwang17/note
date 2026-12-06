//! A server keeping its workspace in a vault: pages written to Markdown files as they
//! change, files changed elsewhere read back (keeping what Markdown can't hold), the
//! trash, the calendar and health logs, and a cache rebuilt from the vault alone.

mod common;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use common::*;
use note_core::api::{CalendarEvent, EventColor, EventInput, HealthData, HealthEntry, HealthInput, Id, Intensity, Me, WorkoutData};
use note_core::doc::{BlockType, NewBlock, Placement, ROOT};
use note_core::rich::{MarkPatch, Marks, RichText};

/// A server keeping `vault`, with its cache in a folder of its own.
struct VaultServer {
    running: Option<note_server::Running>,
    vault: PathBuf,
    cache: tempfile::TempDir,
    user: User,
}

async fn open(vault: &Path) -> VaultServer {
    let cache = tempfile::tempdir().unwrap();
    open_with(vault, cache).await
}

async fn open_with(vault: &Path, cache: tempfile::TempDir) -> VaultServer {
    let mut config = note_server::Config::for_vault(vault, cache.path());
    config.bind = SocketAddr::from(([127, 0, 0, 1], 0));
    config.user_name = "Ann".into();
    config.time_zone = Some("UTC".into());
    let running = note_server::start(config).await.expect("server starts");
    let token = note_server::vault::local_token(&running.state).expect("a session");
    let api = Api::new(&format!("http://{}", running.addr)).with_token(&token);
    let me: Me = api.get("/api/me").await.expect("me");
    let user = User { api, user: me.user, token, ws: me.workspaces[0].id };
    VaultServer { running: Some(running), vault: vault.to_owned(), cache, user }
}

impl VaultServer {
    fn state(&self) -> &note_server::AppState {
        &self.running.as_ref().unwrap().state
    }

    fn base(&self) -> String {
        format!("http://{}", self.running.as_ref().unwrap().addr)
    }

    async fn sync(&self) {
        note_server::vault::sync_now(self.state()).await.expect("sync");
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.vault.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    fn exists(&self, rel: &str) -> bool {
        self.vault.join(rel).exists()
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.vault.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Edits a body as the app does, then waits for it to be saved and written.
    async fn edit(&self, page: Id, f: impl FnOnce(&note_core::doc::BlockDoc, &mut yrs::TransactionMut)) {
        let mut live = Live::connect(&self.base(), &self.user.token).await;
        let doc = live.open(page).await.expect("open");
        live.edit(&doc, f).await;
        let want = doc.view();
        eventually("the edit to arrive", || async { (self.body(page).await.view() == want).then_some(()) }).await;
        live.close().await;
        self.state().docs.flush(self.state(), false).await;
        self.sync().await;
    }

    /// A sub-page shown in its parent's body, as the app makes them.
    async fn sub_page(&self, parent: Id, title: &str) -> Id {
        let req = note_core::api::CreatePage { workspace_id: self.user.ws, parent_id: Some(parent), title: title.into(), add_block: true, ..Default::default() };
        let page: note_core::api::Page = self.user.api.post("/api/pages", &req).await.unwrap();
        page.id
    }

    async fn texts(&self, page: Id) -> Vec<String> {
        let mut live = Live::connect(&self.base(), &self.user.token).await;
        let doc = live.open(page).await.expect("open");
        live.close().await;
        doc.texts()
    }

    async fn body(&self, page: Id) -> LiveDoc {
        let mut live = Live::connect(&self.base(), &self.user.token).await;
        let doc = live.open(page).await.expect("open");
        live.close().await;
        doc
    }

    async fn page_titled(&self, title: &str) -> Option<note_core::api::Page> {
        self.user.tree(self.user.ws).await.pages.into_iter().find(|p| p.title == title && p.deleted_at.is_none())
    }

    async fn stop(&mut self) {
        if let Some(r) = self.running.take() {
            r.stop().await;
        }
    }
}

fn red(text: &str) -> RichText {
    let mut t = RichText::plain(text);
    t.format(0..text.chars().count(), &MarkPatch::Color(Some("red".into())));
    t
}

#[tokio::test]
async fn pages_become_files() {
    let dir = tempfile::tempdir().unwrap();
    let v = open(dir.path()).await;
    // A new vault starts with the welcome page, and its workspace is named after it.
    assert!(v.exists("Getting started.md"), "{:?}", std::fs::read_dir(dir.path()).unwrap().collect::<Vec<_>>());
    let me: Me = v.user.api.get("/api/me").await.unwrap();
    assert_eq!(me.workspaces[0].name, dir.path().file_name().unwrap().to_str().unwrap());
    assert!(v.exists(".notes/foods.json"));

    let trip = v.user.page("Trip plan").await;
    let packing = v.sub_page(trip, "Packing list").await;
    v.edit(trip, |blocks, txn| {
        let mut text = RichText::plain("Flights on Friday");
        text.format(11..17, &MarkPatch::Bold(true));
        blocks.insert(txn, &NewBlock::paragraph(text), &Placement::Start(ROOT.into()));
        blocks.insert(txn, &NewBlock::paragraph(red("Pack light")), &Placement::End(ROOT.into()));
    })
    .await;
    let md = v.read("Trip plan.md");
    assert!(md.contains("Flights on **Friday**"), "{md}");
    assert!(md.contains("[📄 Packing list](Trip%20plan/Packing%20list.md)"), "the sub-page links to its file: {md}");
    assert!(!md.starts_with("# "), "the file's name is the title: {md}");
    assert!(v.exists("Trip plan/Packing list.md"));
    // The sidecar keeps what Markdown can't: the colour.
    let meta: note_core::vault::PageMeta = serde_json::from_str(&v.read(&format!(".notes/pages/{trip}.json"))).unwrap();
    assert_eq!(meta.base, "Trip plan");
    assert!(meta.blocks.iter().any(|b| b.text.iter().any(|r| r.marks.color.as_deref() == Some("red"))), "{meta:?}");
    let _ = packing;
}

#[tokio::test]
async fn renames_moves_and_the_trash() {
    let dir = tempfile::tempdir().unwrap();
    let v = open(dir.path()).await;
    let trip = v.user.page("Trip").await;
    let notes = v.sub_page(trip, "Notes").await;
    v.edit(notes, |blocks, txn| {
        blocks.insert(txn, &NewBlock::paragraph(RichText::plain("Book the hotel")), &Placement::Start(ROOT.into()));
    })
    .await;
    assert!(v.exists("Trip/Notes.md"));

    // Renaming the parent moves its file and its folder, with what other apps put in it.
    v.write("Trip/ticket.txt", "Seat 12A");
    v.sync().await;
    v.user.rename(trip, "Japan trip").await.unwrap();
    v.sync().await;
    assert!(v.exists("Japan trip.md") && v.exists("Japan trip/Notes.md") && v.exists("Japan trip/ticket.txt"));
    std::fs::remove_file(dir.path().join("Japan trip/ticket.txt")).unwrap();
    assert!(!v.exists("Trip.md") && !v.exists("Trip"), "the old file and folder are gone");
    assert!(v.read("Japan trip.md").contains("(Japan%20trip/Notes.md)"));

    // Moved to the top: out of the folder, which goes when empty.
    let first = v.user.tree(v.user.ws).await.pages.iter().filter(|p| p.parent_id.is_none()).map(|p| p.position.clone()).min().unwrap();
    v.user.move_page(notes, None, &note_core::position::key_between(None, Some(&first)).unwrap()).await.unwrap();
    v.sync().await;
    assert!(v.exists("Notes.md") && !v.exists("Japan trip/Notes.md") && !v.exists("Japan trip"));
    assert_eq!(v.read("Notes.md").trim(), "Book the hotel");

    // An upload goes to its page's folder, under its own name, and moves with the page.
    let pic = v.user.upload(notes, "pic.png", "image/png", PNG).await.unwrap();
    let image = NewBlock::new(BlockType::Image).with_props(note_core::doc::BlockProps { asset: pic.id.to_string(), ..Default::default() });
    v.edit(notes, move |blocks, txn| {
        blocks.insert(txn, &image, &Placement::End(ROOT.into()));
    })
    .await;
    assert!(v.exists("Notes/pic.png") && !v.exists(&format!("assets/{}-pic.png", pic.id)));
    assert!(v.read("Notes.md").contains("(Notes/pic.png)"), "{}", v.read("Notes.md"));
    v.user.rename(notes, "Hotel").await.unwrap();
    v.sync().await;
    assert!(v.exists("Hotel/pic.png") && !v.exists("Notes"), "the folder went with the page");
    assert!(v.read("Hotel.md").contains("(Hotel/pic.png)"));
    v.sync().await;
    let live: Vec<String> = v.user.tree(v.user.ws).await.pages.into_iter().filter(|p| p.deleted_at.is_none()).map(|p| p.title).collect();
    assert_eq!(live.iter().filter(|t| *t == "Hotel").count(), 1, "its folder isn't a page of its own: {live:?}");

    // The trash: the page with its sub-pages and files into `.trash/`, back again, then into
    // `.deleted/` for good (Notes never deletes a note). A page taking the trashed one's place
    // in the same change doesn't write over it.
    let day = v.sub_page(notes, "Day 1").await;
    v.edit(day, |blocks, txn| {
        blocks.insert(txn, &NewBlock::paragraph(RichText::plain("Arrive")), &Placement::Start(ROOT.into()));
    })
    .await;
    let other = v.user.page("Other").await;
    v.user.trash(notes).await.unwrap();
    v.user.rename(other, "Hotel").await.unwrap();
    v.sync().await;
    assert!(v.exists(".trash/Hotel.md") && v.exists(".trash/Hotel/Day 1.md") && v.exists(".trash/Hotel/pic.png"));
    assert_eq!(v.read(".trash/Hotel.md").lines().next(), Some("Book the hotel"));
    assert!(v.exists("Hotel.md") && !v.exists("Hotel"), "the other page in its place");
    v.user.trash(other).await.unwrap();
    v.user.restore(notes).await.unwrap();
    v.sync().await;
    assert!(v.exists("Hotel.md") && v.exists("Hotel/Day 1.md") && v.exists("Hotel/pic.png") && !v.exists(".trash/Hotel"));
    assert_eq!(v.read("Hotel/Day 1.md").trim(), "Arrive");
    let got = v.user.api.download(&format!("/api/assets/{}", pic.id)).await.unwrap();
    assert_eq!(got.bytes, PNG, "the upload followed");
    v.user.trash(notes).await.unwrap();
    v.user.delete_forever(notes).await.unwrap();
    v.sync().await;
    assert!(v.exists(".deleted/Hotel.md") && v.exists(".deleted/Hotel/Day 1.md") && v.exists(".deleted/Hotel/pic.png"));
    assert!(!v.exists("Hotel.md") && !v.exists(".trash/Hotel.md") && !v.exists(&format!(".notes/pages/{notes}.json")));
}

#[tokio::test]
async fn files_changed_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let v = open(dir.path()).await;
    let plan = v.user.page("Plan").await;
    v.edit(plan, |blocks, txn| {
        blocks.insert(txn, &NewBlock::paragraph(red("Keep this red")), &Placement::Start(ROOT.into()));
        blocks.insert(txn, &NewBlock::new(BlockType::Toggle).with_text(RichText::plain("Details")), &Placement::End(ROOT.into()));
    })
    .await;

    // Another app adds a line and a new note linking back, while the plan is open here: its
    // editor gets the line live (pages nobody has open are changed without a room).
    let mut live = Live::connect(&v.base(), &v.user.token).await;
    let open_plan = live.open(plan).await.expect("open");
    let edited = format!("{}\nAdded in another app.\n", v.read("Plan.md"));
    v.write("Plan.md", &edited);
    v.write("Ideas/Ideas.md", "See [[Plan]] for dates.\n");
    v.write("Ideas/Later.md", "Someday.\n");
    v.sync().await;
    live.receive_until(&open_plan, "the line from the other app", |d| d.texts().last().map(String::as_str) == Some("Added in another app.")).await;
    live.close().await;
    let body = v.body(plan).await;
    assert_eq!(body.texts(), vec!["Keep this red", "Details", "Added in another app."]);
    let view = body.view();
    assert!(view.blocks[0].text.segments().all(|s| s.marks.color.as_deref() == Some("red")), "unchanged blocks keep their colour");
    assert_eq!(view.blocks[1].kind, BlockType::Toggle, "and their type");
    assert_eq!(v.read("Plan.md"), edited, "the file stays as written there");

    // The new notes: a page with a sub-page, linking to the plan.
    let ideas = v.page_titled("Ideas").await.expect("a page for the new note");
    let later = v.page_titled("Later").await.expect("its sub-page");
    assert_eq!(later.parent_id, Some(ideas.id));
    let links = v.user.links(v.user.ws).await.unwrap();
    assert!(links.iter().any(|l| l.source == ideas.id && l.target == plan), "{links:?}");
    assert_eq!(v.read("Ideas/Ideas.md"), "See [[Plan]] for dates.\n", "not rewritten");

    // Renamed elsewhere: the same page, with the new title.
    std::fs::rename(dir.path().join("Ideas/Later.md"), dir.path().join("Ideas/Someday.md")).unwrap();
    v.sync().await;
    let someday = v.page_titled("Someday").await.expect("renamed");
    assert_eq!(someday.id, later.id);

    // Deleted elsewhere: to the trash; put back, the same page again.
    let kept = v.read("Ideas/Someday.md");
    std::fs::remove_file(dir.path().join("Ideas/Someday.md")).unwrap();
    v.sync().await;
    assert!(v.page_titled("Someday").await.is_none());
    v.write("Ideas/Someday.md", &kept);
    v.sync().await;
    assert_eq!(v.page_titled("Someday").await.map(|p| p.id), Some(later.id));

    // Trashed here, then deleted from `.trash/` elsewhere: restoring writes it again.
    v.user.trash(later.id).await.unwrap();
    v.sync().await;
    std::fs::remove_file(dir.path().join(".trash/Someday.md")).unwrap();
    v.user.restore(later.id).await.unwrap();
    v.sync().await;
    assert_eq!(v.read("Ideas/Someday.md"), "Someday.\n");
    v.sync().await;
    assert!(v.page_titled("Someday").await.is_some(), "and it stays");

    // Edited here again: now the file is written from the page.
    v.edit(plan, |blocks, txn| {
        blocks.insert(txn, &NewBlock::paragraph(RichText::plain("Last line")), &Placement::End(ROOT.into()));
    })
    .await;
    assert!(v.read("Plan.md").ends_with("Last line\n"), "{}", v.read("Plan.md"));
}

#[tokio::test]
async fn opening_a_folder_of_notes_and_its_gallery() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("Projects/Website")).unwrap();
    std::fs::create_dir_all(root.join("attachments")).unwrap();
    std::fs::create_dir_all(root.join(".obsidian")).unwrap();
    std::fs::write(root.join("Home.md"), "# Home\n\n- [ ] Water plants\n\n![[photo.png]]\n").unwrap();
    std::fs::write(root.join("Projects/Website/Website.md"), "Launch in May.\n").unwrap();
    std::fs::write(root.join("Projects/Website/Copy.md"), "Hello\n").unwrap();
    std::fs::write(root.join("attachments/photo.png"), PNG).unwrap();
    // A folder of files and no note (a course's slides): a page that shows them.
    std::fs::create_dir_all(root.join("Course/Week 1")).unwrap();
    std::fs::write(root.join("Course/Week 1/slide.png"), PNG).unwrap();
    std::fs::write(root.join("Course/Week 1/lecture.pdf"), b"%PDF-1.4\n").unwrap();
    std::fs::create_dir_all(root.join(".gallery/Garden")).unwrap();
    std::fs::write(root.join(".gallery/sunset.png"), PNG).unwrap();
    std::fs::write(root.join(".gallery/Garden/About.md"), "Tulips.\n").unwrap();
    let before: Vec<(PathBuf, Vec<u8>)> = ["Home.md", "Projects/Website/Website.md", "Projects/Website/Copy.md"].iter().map(|p| (root.join(p), std::fs::read(root.join(p)).unwrap())).collect();

    let v = open(root).await;
    v.sync().await;
    assert!(!v.exists("Getting started.md"), "a folder with notes gets no welcome page");
    let home = v.page_titled("Home").await.expect("Home");
    let projects = v.page_titled("Projects").await.expect("a page for the folder");
    let website = v.page_titled("Website").await.expect("the folder's note");
    let copy = v.page_titled("Copy").await.expect("Copy");
    assert_eq!(website.parent_id, Some(projects.id));
    assert_eq!(copy.parent_id, Some(website.id));
    // The gallery's pictures and notes are left to the gallery.
    let titles: Vec<String> = v.user.tree(v.user.ws).await.pages.into_iter().map(|p| p.title).collect();
    assert!(!titles.iter().any(|t| ["About", "Garden", "sunset", ".gallery"].contains(&t.as_str())), "{titles:?}");
    let body = v.body(home.id).await;
    assert_eq!(body.kinds(), vec![BlockType::Todo, BlockType::Image]);
    // The image is the vault's own file.
    let asset = body.view().blocks[1].props.asset.clone();
    let file = v.user.api.download(&format!("/api/assets/{asset}")).await.unwrap();
    assert_eq!(file.bytes, PNG);
    for (path, data) in before {
        assert_eq!(std::fs::read(&path).unwrap(), data, "{} is left as it was", path.display());
    }
    // Every folder's page gets its note; a folder whose files the notes show gets no page.
    assert!(v.exists("Projects.md") && v.exists("Course.md") && v.exists("Course/Week 1.md"));
    assert!(!titles.iter().any(|t| t == "attachments"), "{titles:?}");
    let week = v.page_titled("Week 1").await.expect("a page for the folder of files");
    assert_eq!(week.parent_id, Some(v.page_titled("Course").await.unwrap().id));
    assert_eq!(v.body(week.id).await.kinds(), vec![BlockType::File, BlockType::Image]);
    // By name: numbers, A–Z, Hangul, Japanese.
    let top: Vec<String> = v.user.tree(v.user.ws).await.pages.into_iter().filter(|p| p.parent_id.is_none()).map(|p| p.title).collect();
    assert_eq!(top, ["Course", "Home", "Projects"]);
    // Which page a file is (the app's file tree opens a vault's Markdown files as their pages).
    for (path, page) in [("Home.md", Some(home.id)), ("Projects/Website/Website.md", Some(website.id)), ("Projects/Website/Copy.md", Some(copy.id)), ("Projects.md", Some(projects.id)), ("attachments/photo.png", None)] {
        let found: Option<Id> = v.user.api.get(&format!("/api/vault/page?path={path}")).await.unwrap();
        assert_eq!(found, page, "{path}");
    }
    // Saved in another program through Notes: the vault's file itself changes, and the page
    // still shows it.
    let edited = [PNG, b"edited"].concat();
    let _: note_core::api::Asset = v.user.api.replace(&format!("/api/assets/{asset}"), "photo.png", "image/png", edited.clone()).await.unwrap();
    assert_eq!(std::fs::read(root.join("attachments/photo.png")).unwrap(), edited);
    v.sync().await;
    assert_eq!(v.body(home.id).await.view().blocks[1].props.asset, asset);
    assert_eq!(v.user.api.download(&format!("/api/assets/{asset}")).await.unwrap().bytes, edited);

    // A new page in the folder's page goes in the folder; the note inside its folder stays.
    v.sub_page(website.id, "Launch").await;
    v.sync().await;
    assert!(v.exists("Projects/Website/Launch.md") && v.exists("Projects/Website/Website.md"));

    // A page named after the gallery keeps its name: its sub-pages' folder isn't the gallery's.
    let gallery = v.user.page("Gallery").await;
    v.sub_page(gallery, "Favourites").await;
    v.sync().await;
    assert!(v.exists("Gallery.md") && v.exists("Gallery/Favourites.md"));
    assert!(!v.exists(".gallery/Favourites.md") && v.exists(".gallery/sunset.png") && v.exists(".gallery/Garden/About.md"));
}

#[tokio::test]
async fn calendar_and_health_logs() {
    let dir = tempfile::tempdir().unwrap();
    let v = open(dir.path()).await;
    let trip = v.user.page("Trip").await;
    let at = |h: u32| chrono::NaiveDate::from_ymd_opt(2026, 10, 16).unwrap().and_hms_opt(h, 0, 0).unwrap().and_utc();
    let input = EventInput { title: "Flight".into(), all_day: false, starts_at: Some(at(9)), ends_at: Some(at(11)), start_date: None, end_date: None, page_id: Some(trip), color: EventColor::Blue };
    let flight: CalendarEvent = v.user.api.post(&format!("/api/workspaces/{}/events", v.user.ws), &input).await.unwrap();
    let run = HealthInput {
        date: chrono::NaiveDate::from_ymd_opt(2026, 10, 10).unwrap(),
        note: String::new(),
        data: HealthData::Workout(WorkoutData { activity: "Run".into(), duration_sec: 2400, distance_km: Some(8.0), intensity: Intensity::High, calories: Some(350) }),
    };
    let _: HealthEntry = v.user.api.post(&format!("/api/workspaces/{}/health", v.user.ws), &run).await.unwrap();
    v.sync().await;
    let cal = v.read("Calendar.md");
    assert!(cal.contains("**Flight** — [📄 Trip](Trip.md)") || cal.contains("**Flight**"), "{cal}");
    assert!(v.read("Health/Workouts.md").contains("| 2026-10-10 | Ann | Run |"), "{}", v.read("Health/Workouts.md"));

    // An event added in the file; the old one keeps its colour.
    v.write("Calendar.md", &format!("{cal}- 2026-10-20 (all day) · **Holiday**\n"));
    v.sync().await;
    let range = "first_day=2026-10-01&last_day=2026-10-31&from=2026-10-01T00:00:00Z&to=2026-11-01T00:00:00Z";
    let events: Vec<CalendarEvent> = v.user.api.get(&format!("/api/workspaces/{}/events?{range}", v.user.ws)).await.unwrap();
    assert_eq!(events.len(), 2, "{events:?}");
    let kept = events.iter().find(|e| e.title == "Flight").unwrap();
    assert_eq!((kept.id, kept.color, kept.page_id), (flight.id, EventColor::Blue, Some(trip)));
    assert!(events.iter().any(|e| e.title == "Holiday" && e.all_day));
}

#[tokio::test]
async fn settles_when_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = open(dir.path()).await;
    v.user.page("Trip").await;
    v.sync().await;
    v.stop().await;
    // Opened again: its first read finds the calendar and health sidecars.
    let v = open_with(dir.path(), v.cache).await;
    v.sync().await;
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    // What the vault last wrote of itself isn't read as a change: nothing is written again.
    let times = || ["calendar.json", "health.json"].map(|f| std::fs::metadata(v.vault.join(".notes").join(f)).unwrap().modified().unwrap());
    let before = times();
    v.sync().await;
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert_eq!(times(), before);
}

#[tokio::test]
async fn opened_again_it_answers_from_the_cache_and_reads_behind() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = open(dir.path()).await;
    let trip = v.user.page("Trip").await;
    let notes = v.user.page("Notes").await;
    v.sync().await;
    v.stop().await;
    // Changed while Notes was closed.
    v.write("Trip.md", "Pack the tent.\n");
    v.write("Ideas.md", "Someday.\n");

    let mut v = open_with(dir.path(), v.cache).await;
    // Every page the cache knows is there at once; an edit right away isn't lost to the read.
    assert!(v.page_titled("Trip").await.is_some());
    v.user.rename(notes, "Journal").await.unwrap();
    // The files are read behind it, without being asked.
    eventually("the new note", || async { v.page_titled("Ideas").await }).await;
    eventually("the edited note", || async { (v.body(trip).await.texts() == ["Pack the tent."]).then_some(()) }).await;
    v.sync().await;
    assert!(v.exists("Journal.md") && !v.exists("Notes.md"));
    let mut titles: Vec<String> = v.user.tree(v.user.ws).await.pages.into_iter().filter(|p| p.deleted_at.is_none()).map(|p| p.title).collect();
    titles.sort();
    assert_eq!(titles, ["Getting started", "Ideas", "Journal", "Trip"]);

    // Closed before its first read, with nothing to write: the files are left alone.
    v.stop().await;
    let before = std::fs::metadata(dir.path().join("Trip.md")).unwrap().modified().unwrap();
    let mut v = open_with(dir.path(), v.cache).await;
    v.stop().await;
    assert_eq!(std::fs::metadata(dir.path().join("Trip.md")).unwrap().modified().unwrap(), before);
    assert!(v.exists("Journal.md") && v.exists("Ideas.md"));
}

#[tokio::test]
async fn the_vault_alone_rebuilds_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    // A note with a picture beside it, as another app keeps them.
    std::fs::write(dir.path().join("Photo.md"), "Look:

![a photo](photo.png)
").unwrap();
    std::fs::write(dir.path().join("photo.png"), PNG).unwrap();
    let mut v = open(dir.path()).await;
    let trip = v.user.page("Trip").await;
    let child = v.sub_page(trip, "Day 1").await;
    v.edit(trip, |blocks, txn| {
        blocks.insert(txn, &NewBlock::paragraph(red("Red stays red")), &Placement::Start(ROOT.into()));
        blocks.insert(txn, &NewBlock::paragraph(RichText::styled("Day 1", Marks { page: Some(child.to_string()), ..Default::default() })), &Placement::End(ROOT.into()));
        // Tabbed in twice with nothing above to go inside: an indent Markdown can't hold.
        blocks.insert(txn, &NewBlock::paragraph(RichText::plain("Pack light")).with_props(note_core::doc::BlockProps { indent: 2, ..Default::default() }), &Placement::End(ROOT.into()));
    })
    .await;
    v.user.api.patch::<note_core::api::Page>(&format!("/api/pages/{trip}"), &note_core::api::UpdatePage { icon: Some(Some("🧳".into())), ..Default::default() }).await.unwrap();
    v.user.favorite(child, true).await.unwrap();
    // A picture uploaded here (stored as `assets/<id>-pic.png`).
    let pic = v.user.upload(trip, "pic.png", "image/png", PNG).await.unwrap();
    let image = NewBlock::new(BlockType::Image).with_props(note_core::doc::BlockProps { asset: pic.id.to_string(), ..Default::default() });
    v.edit(trip, move |blocks, txn| {
        blocks.insert(txn, &image, &Placement::End(ROOT.into()));
    })
    .await;
    let at = chrono::NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();
    let input = EventInput { title: "Flight".into(), all_day: true, starts_at: None, ends_at: None, start_date: Some(at), end_date: Some(at), page_id: Some(trip), color: EventColor::Rose };
    let _: CalendarEvent = v.user.api.post(&format!("/api/workspaces/{}/events", v.user.ws), &input).await.unwrap();
    v.sync().await;
    v.stop().await;

    // Another computer: the same vault, an empty cache.
    let w = open(dir.path()).await;
    w.sync().await;
    let tree = w.user.tree(w.user.ws).await;
    let page = tree.pages.iter().find(|p| p.id == trip).expect("the same page, by id");
    assert_eq!(page.icon.as_deref(), Some("🧳"));
    assert!(tree.pages.iter().any(|p| p.id == child && p.parent_id == Some(trip)));
    assert_eq!(tree.favorites, vec![child]);
    let body = w.body(trip).await;
    let view = body.view();
    assert!(view.blocks[0].text.segments().all(|s| s.marks.color.as_deref() == Some("red")), "exactly as it was: {view:?}");
    assert!(view.blocks.iter().any(|b| b.text.as_str() == "Pack light" && b.props.indent == 2), "the indent: {view:?}");
    assert!(view.walk().iter().any(|(b, _)| b.text.segments().any(|s| s.marks.page.as_deref() == Some(child.to_string().as_str()))), "the page link");
    let range = "first_day=2026-10-01&last_day=2026-10-31&from=2026-10-01T00:00:00Z&to=2026-11-01T00:00:00Z";
    let events: Vec<CalendarEvent> = w.user.api.get(&format!("/api/workspaces/{}/events?{range}", w.user.ws)).await.unwrap();
    assert_eq!(events.iter().map(|e| (e.title.as_str(), e.color, e.page_id)).collect::<Vec<_>>(), vec![("Flight", EventColor::Rose, Some(trip))]);
    assert_eq!(w.texts(trip).await[0], "Red stays red");
    // Both pictures still show: their blocks name files the new cache knows.
    let photo = tree.pages.iter().find(|p| p.title == "Photo").expect("the note").id;
    for page in [trip, photo] {
        let view = w.body(page).await.view();
        let asset = view.walk().into_iter().find(|(b, _)| b.kind == BlockType::Image).map(|(b, _)| b.props.asset.clone()).expect("an image block");
        let got = w.user.api.download(&format!("/api/assets/{asset}")).await.unwrap_or_else(|e| panic!("the picture of {page}: {e:?}"));
        assert_eq!(got.bytes, PNG);
    }
    let _ = &v.cache;
}


/// A reading cut off before it wrote the sidecars leaves pages in the cache that no sidecar
/// knows: read again, the files are those pages, not new ones beside them (they were taken as
/// new, and the old ones written out empty as "Novel (2)": 35,000 empty notes in a vault).
#[tokio::test]
async fn pages_without_sidecars_keep_their_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Novel.md"), "Chapters\n").unwrap();
    std::fs::create_dir(dir.path().join("Novel")).unwrap();
    std::fs::write(dir.path().join("Novel/Ch 1.md"), "It was a dark night.\n").unwrap();
    let mut v = open(dir.path()).await;
    v.sync().await;
    let novel = v.page_titled("Novel").await.expect("the note").id;
    let ch1 = v.page_titled("Ch 1").await.expect("the chapter").id;
    v.stop().await;
    for id in [novel, ch1] {
        std::fs::remove_file(dir.path().join(format!(".notes/pages/{id}.json"))).unwrap();
    }
    rusqlite::Connection::open(v.cache.path().join("notes.sqlite3")).unwrap().execute("DELETE FROM vault_state", []).unwrap();

    let w = open_with(dir.path(), v.cache).await;
    w.sync().await;
    let live: Vec<(Id, String)> = w.user.tree(w.user.ws).await.pages.into_iter().filter(|p| p.deleted_at.is_none()).map(|p| (p.id, p.title)).collect();
    assert_eq!(live.iter().filter(|(_, t)| t == "Novel" || t == "Ch 1").cloned().collect::<HashSet<_>>(), HashSet::from([(novel, "Novel".to_owned()), (ch1, "Ch 1".to_owned())]));
    assert!(!w.exists("Novel (2).md") && !w.exists("Novel (2)"));
    assert_eq!(w.texts(ch1).await, vec!["It was a dark night."]);
}

#[tokio::test]
async fn notices_changes_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let v = open(dir.path()).await;
    // No `sync`: the server watches the folder, and writes on its own.
    v.write("Inbox.md", "Call the plumber.\n");
    let inbox = eventually("the new note to show up", || async { v.page_titled("Inbox").await }).await;
    assert_eq!(v.texts(inbox.id).await, vec!["Call the plumber."]);
    v.user.rename(inbox.id, "Errands").await.unwrap();
    eventually("the file to be renamed", || async { v.exists("Errands.md").then_some(()) }).await;
    assert!(!v.exists("Inbox.md"));
}

/// Files of a vault belong to no page in particular: exporting any page that links one brings it.
#[tokio::test(flavor = "multi_thread")]
async fn exporting_a_page_brings_the_vault_files_it_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("attachments")).unwrap();
    std::fs::write(root.join("attachments/photo.png"), PNG).unwrap();
    // A folder of files and no note (a course's slides): a page that shows them.
    std::fs::create_dir_all(root.join("Course/Week 1")).unwrap();
    std::fs::write(root.join("Course/Week 1/slide.png"), PNG).unwrap();
    std::fs::write(root.join("Course/Week 1/lecture.pdf"), b"%PDF-1.4\n").unwrap();
    std::fs::write(root.join("One.md"), "![a](attachments/photo.png)\n").unwrap();
    std::fs::write(root.join("Two.md"), "![b](attachments/photo.png)\n").unwrap();
    let v = open(root).await;
    v.sync().await;
    for title in ["One", "Two"] {
        let page = v.page_titled(title).await.expect("a page");
        let file = v.user.api.download(&format!("/api/export?scope=page&page={}", page.id)).await.unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file.bytes)).unwrap();
        let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        assert!(!names.iter().any(|n| n == note_core::export::ERRORS_FILE), "{title}: {names:?}");
        let asset = names.iter().find(|n| n.starts_with("assets/")).unwrap_or_else(|| panic!("{title}: {names:?}")).clone();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name(&asset).unwrap(), &mut data).unwrap();
        assert_eq!(data, PNG);
        let mut md = String::new();
        std::io::Read::read_to_string(&mut zip.by_name(&format!("{title}.md")).unwrap(), &mut md).unwrap();
        assert!(md.contains(&format!("({asset})")), "{md}");
    }
}

