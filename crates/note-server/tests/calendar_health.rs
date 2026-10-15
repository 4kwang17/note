//! Calendar events, daily notes (per person), health logs (own entries, owner deletes,
//! meals made of foods), workout days, the food database, and their live notices.

mod common;

use chrono::{DateTime, NaiveDate, Utc};
use common::*;
use note_core::api::{
    CalendarEvent, DailyNote, EventColor, EventInput, Food, FoodInput, FoodUnit, HealthData, HealthEntry, HealthInput, Id, Intensity,
    MealData, MealType, Nutrients, OpenDailyNote, Role, ShareRole, SleepData, Topic, WorkoutData,
};

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn instant(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn timed(title: &str, start: &str, end: &str) -> EventInput {
    EventInput {
        title: title.into(),
        all_day: false,
        starts_at: Some(instant(start)),
        ends_at: Some(instant(end)),
        start_date: None,
        end_date: None,
        page_id: None,
        color: EventColor::Default,
    }
}

fn all_day(title: &str, start: &str, end: &str) -> EventInput {
    EventInput {
        title: title.into(),
        all_day: true,
        starts_at: None,
        ends_at: None,
        start_date: Some(date(start)),
        end_date: Some(date(end)),
        page_id: None,
        color: EventColor::Blue,
    }
}

async fn create_event(user: &User, ws: Id, input: &EventInput) -> ApiResult<CalendarEvent> {
    user.api.post(&format!("/api/workspaces/{ws}/events"), input).await
}

async fn update_event(user: &User, id: Id, input: &EventInput) -> ApiResult<CalendarEvent> {
    user.api.patch(&format!("/api/events/{id}"), input).await
}

async fn delete_event(user: &User, id: Id) -> ApiResult<()> {
    user.api.delete(&format!("/api/events/{id}")).await
}

/// Events of the month view of October 2026 (UTC).
async fn october(user: &User, ws: Id) -> ApiResult<Vec<CalendarEvent>> {
    let range = [("first_day", "2026-09-28"), ("last_day", "2026-11-08"), ("from", "2026-09-28T00:00:00Z"), ("to", "2026-11-09T00:00:00Z")];
    user.api.get_query(&format!("/api/workspaces/{ws}/events"), &range).await
}

async fn daily_note(user: &User, ws: Id, day: &str) -> ApiResult<DailyNote> {
    user.api.post(&format!("/api/workspaces/{ws}/daily-notes"), &OpenDailyNote { date: date(day) }).await
}

/// Owner, two workspace editors, a workspace viewer and an outsider.
async fn team(server: &Server) -> (User, User, User, User, User) {
    let owner = server.signup_named("owner@example.com", "Owner").await;
    let editor = server.signup_named("editor@example.com", "Editor One").await;
    let editor2 = server.signup_named("editor2@example.com", "Editor Two").await;
    let viewer = server.signup_named("viewer@example.com", "Viewer").await;
    let outsider = server.signup_named("outsider@example.com", "Outsider").await;
    server.add_member(&owner, owner.ws, &editor, Role::Editor).await;
    server.add_member(&owner, owner.ws, &editor2, Role::Editor).await;
    server.add_member(&owner, owner.ws, &viewer, Role::Viewer).await;
    (owner, editor, editor2, viewer, outsider)
}

// ---------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn editors_manage_events_and_members_list_them_by_range() {
    let server = Server::start().await;
    let (owner, editor, _, viewer, _) = team(&server).await;
    let ws = owner.ws;

    let standup = create_event(&editor, ws, &timed("  Standup ", "2026-10-09T09:00:00Z", "2026-10-09T09:15:00Z")).await.unwrap();
    assert_eq!((standup.title.as_str(), standup.all_day, standup.created_by, standup.workspace_id), ("Standup", false, Some(editor.id()), ws));
    assert_eq!(standup.starts_at, Some(instant("2026-10-09T09:00:00Z")));
    let offsite = create_event(&owner, ws, &all_day("Offsite", "2026-10-31", "2026-11-02")).await.unwrap();
    assert_eq!((offsite.start_date, offsite.end_date, offsite.color), (Some(date("2026-10-31")), Some(date("2026-11-02")), EventColor::Blue));
    create_event(&owner, ws, &all_day("Later", "2026-12-01", "2026-12-01")).await.unwrap();
    create_event(&owner, ws, &all_day("Earlier", "2026-09-01", "2026-09-27")).await.unwrap();
    // Range edges: a timed event ending as the range starts is in, one starting as it ends is out.
    create_event(&owner, ws, &timed("Ends at the start", "2026-09-27T23:00:00Z", "2026-09-28T00:00:00Z")).await.unwrap();
    create_event(&owner, ws, &timed("Starts at the end", "2026-11-09T00:00:00Z", "2026-11-09T01:00:00Z")).await.unwrap();
    create_event(&owner, ws, &all_day("Spans the start", "2026-09-20", "2026-09-28")).await.unwrap();

    let titles: Vec<String> = october(&viewer, ws).await.unwrap().into_iter().map(|e| e.title).collect();
    assert_eq!(titles, vec!["Spans the start", "Ends at the start", "Standup", "Offsite"]);

    // Editors change any event; colours and times are kept as given.
    let mut moved = timed("Standup (moved)", "2026-10-10T09:00:00Z", "2026-10-10T09:15:00Z");
    moved.color = EventColor::Green;
    let updated = update_event(&owner, standup.id, &moved).await.unwrap();
    assert_eq!((updated.title.as_str(), updated.color, updated.created_by), ("Standup (moved)", EventColor::Green, Some(editor.id())));
    // Timed ↔ all-day.
    let updated = update_event(&editor, standup.id, &all_day("Standup day", "2026-10-10", "2026-10-10")).await.unwrap();
    assert_eq!((updated.all_day, updated.starts_at, updated.start_date), (true, None, Some(date("2026-10-10"))));

    delete_event(&editor, offsite.id).await.unwrap();
    let titles: Vec<String> = october(&owner, ws).await.unwrap().into_iter().map(|e| e.title).collect();
    assert_eq!(titles, vec!["Spans the start", "Ends at the start", "Standup day"]);
    expect_status(delete_event(&editor, offsite.id).await, StatusCode::NOT_FOUND);
    expect_status(update_event(&editor, offsite.id, &moved).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn viewers_cannot_change_events_and_outsiders_cannot_see_them() {
    let server = Server::start().await;
    let (owner, _, _, viewer, outsider) = team(&server).await;
    let ws = owner.ws;
    let event = create_event(&owner, ws, &all_day("Private", "2026-10-15", "2026-10-15")).await.unwrap();
    let nope = all_day("Nope", "2026-10-15", "2026-10-15");

    expect_status(create_event(&viewer, ws, &nope).await, StatusCode::FORBIDDEN);
    expect_status(update_event(&viewer, event.id, &nope).await, StatusCode::FORBIDDEN);
    expect_status(delete_event(&viewer, event.id).await, StatusCode::FORBIDDEN);
    expect_status(october(&outsider, ws).await, StatusCode::NOT_FOUND);
    expect_status(create_event(&outsider, ws, &nope).await, StatusCode::NOT_FOUND);
    expect_status(update_event(&outsider, event.id, &nope).await, StatusCode::NOT_FOUND);
    expect_status(delete_event(&outsider, event.id).await, StatusCode::NOT_FOUND);
    assert_eq!(october(&viewer, ws).await.unwrap(), vec![event]);
}

#[tokio::test(flavor = "multi_thread")]
async fn events_are_checked() {
    let server = Server::start().await;
    let (owner, _, _, _, outsider) = team(&server).await;
    let ws = owner.ws;
    let bad_request = StatusCode::BAD_REQUEST;

    expect_status(create_event(&owner, ws, &timed("Backwards", "2026-10-09T10:00:00Z", "2026-10-09T09:00:00Z")).await, bad_request);
    expect_status(create_event(&owner, ws, &all_day("Backwards", "2026-10-09", "2026-10-08")).await, bad_request);
    let mut mixed = all_day("Mixed", "2026-10-09", "2026-10-09");
    mixed.starts_at = Some(instant("2026-10-09T10:00:00Z"));
    expect_status(create_event(&owner, ws, &mixed).await, bad_request);
    let mut mixed = timed("Mixed", "2026-10-09T09:00:00Z", "2026-10-09T10:00:00Z");
    mixed.start_date = Some(date("2026-10-09"));
    expect_status(create_event(&owner, ws, &mixed).await, bad_request);
    let mut missing = all_day("Missing", "2026-10-09", "2026-10-09");
    missing.end_date = None;
    expect_status(create_event(&owner, ws, &missing).await, bad_request);
    let mut missing = timed("Missing", "2026-10-09T09:00:00Z", "2026-10-09T10:00:00Z");
    missing.ends_at = None;
    expect_status(create_event(&owner, ws, &missing).await, bad_request);
    for title in ["", "   ", &"x".repeat(201)] {
        expect_status(create_event(&owner, ws, &all_day(title, "2026-10-09", "2026-10-09")).await, bad_request);
    }
    // A zero-length timed event is fine; so is a 200-character title.
    create_event(&owner, ws, &timed("Instant", "2026-10-09T09:00:00Z", "2026-10-09T09:00:00Z")).await.unwrap();
    create_event(&owner, ws, &all_day(&"x".repeat(200), "2026-10-09", "2026-10-09")).await.unwrap();

    // A linked page must be in the workspace.
    let foreign = outsider.page("Theirs").await;
    let mut linked = all_day("Linked", "2026-10-09", "2026-10-09");
    linked.page_id = Some(foreign);
    expect_status(create_event(&owner, ws, &linked).await, bad_request);
    linked.page_id = Some(Id::new_v4());
    expect_status(create_event(&owner, ws, &linked).await, bad_request);
    let ours = owner.page("Ours").await;
    linked.page_id = Some(ours);
    let event = create_event(&owner, ws, &linked).await.unwrap();
    assert_eq!(event.page_id, Some(ours));
    linked.page_id = Some(foreign);
    expect_status(update_event(&owner, event.id, &linked).await, bad_request);
    // Deleting the page forever unlinks it.
    owner.trash(ours).await.unwrap();
    owner.delete_forever(ours).await.unwrap();
    let events = october(&owner, ws).await.unwrap();
    assert_eq!(events.iter().find(|e| e.id == event.id).unwrap().page_id, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn event_changes_are_announced_to_the_members() {
    let server = Server::start().await;
    let (owner, editor, _, viewer, outsider) = team(&server).await;
    let ws = owner.ws;
    let mut viewer_live = server.live(&viewer).await;
    let mut outsider_live = server.live(&outsider).await;
    let topic = Topic::Calendar { workspace: ws };

    let event = create_event(&editor, ws, &all_day("Live", "2026-10-09", "2026-10-09")).await.unwrap();
    viewer_live.invalidated(topic.clone()).await;
    update_event(&owner, event.id, &all_day("Live 2", "2026-10-10", "2026-10-10")).await.unwrap();
    viewer_live.invalidated(topic.clone()).await;
    delete_event(&owner, event.id).await.unwrap();
    viewer_live.invalidated(topic.clone()).await;
    outsider_live.not_invalidated(topic).await;
}

// ---------------------------------------------------------------------------
// Daily notes
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn daily_notes_are_one_per_person_and_date() {
    let server = Server::start().await;
    let (owner, editor, _, _, _) = team(&server).await;
    let ws = owner.ws;

    // Concurrent opens of the same day make one note.
    let opens = futures_util::future::join_all((0..5).map(|_| daily_note(&owner, ws, "2026-10-09"))).await;
    let notes: Vec<DailyNote> = opens.into_iter().map(|r| r.unwrap()).collect();
    assert!(notes.iter().all(|n| n.page_id == notes[0].page_id), "{:?}", notes.iter().map(|n| n.page_id).collect::<Vec<_>>());
    assert_eq!(notes.iter().filter(|n| n.created).count(), 1);
    let oct9 = notes[0].page_id;
    let oct10 = daily_note(&owner, ws, "2026-10-10").await.unwrap();
    assert!(oct10.created);

    // Both under one "Daily notes" page at the top level, newest first.
    let tree = owner.tree(ws).await;
    let roots: Vec<_> = tree.pages.iter().filter(|p| p.daily_root).collect();
    assert_eq!(roots.len(), 1);
    let root = roots[0];
    assert_eq!((root.title.as_str(), root.icon.as_deref(), root.parent_id), ("Daily notes", Some("📅"), None));
    let mut kids: Vec<_> = tree.pages.iter().filter(|p| p.parent_id == Some(root.id)).collect();
    kids.sort_by(|a, b| a.position.cmp(&b.position));
    assert_eq!(kids.iter().map(|p| (p.id, p.title.as_str())).collect::<Vec<_>>(), vec![(oct10.page_id, "2026-10-10"), (oct9, "2026-10-09")]);
    assert_eq!(kids[1].daily_date, Some(date("2026-10-09")));
    // The root's body lists its notes in the same order.
    assert_eq!(server.body(&owner, root.id).await.subpages(), vec![oct10.page_id, oct9]);
    // Asking again finds the same note.
    let again = daily_note(&owner, ws, "2026-10-09").await.unwrap();
    assert_eq!((again.page_id, again.created), (oct9, false));

    // Daily notes are per person: the editor gets their own note and root for that date.
    let theirs = daily_note(&editor, ws, "2026-10-09").await.unwrap();
    assert!(theirs.created);
    assert_ne!(theirs.page_id, oct9);
    let detail = editor.detail(theirs.page_id).await.unwrap();
    assert_ne!(detail.page.parent_id, Some(root.id));
    assert_eq!(detail.ancestors.len(), 1);
    assert_eq!(owner.access(theirs.page_id).await, None);
    assert_eq!(editor.access(oct9).await, None);
    assert_eq!(daily_note(&owner, ws, "2026-10-09").await.unwrap().page_id, oct9);
    // And per workspace.
    let other_ws = owner.workspace("Other").await;
    assert_ne!(daily_note(&owner, other_ws, "2026-10-09").await.unwrap().page_id, oct9);
}

#[tokio::test(flavor = "multi_thread")]
async fn viewers_and_outsiders_get_no_daily_notes() {
    let server = Server::start().await;
    let (owner, _, _, viewer, outsider) = team(&server).await;
    let ws = owner.ws;
    expect_status(daily_note(&viewer, ws, "2026-10-09").await, StatusCode::NOT_FOUND);

    // Sharing the owner's note with the viewer gives access to that page, but it isn't the
    // viewer's note for the day.
    let note = daily_note(&owner, ws, "2026-10-09").await.unwrap();
    owner.share(note.page_id, viewer.email(), ShareRole::Viewer).await;
    expect_status(daily_note(&viewer, ws, "2026-10-09").await, StatusCode::NOT_FOUND);
    expect_status(daily_note(&viewer, ws, "2030-01-01").await, StatusCode::NOT_FOUND);
    expect_status(daily_note(&outsider, ws, "2026-10-09").await, StatusCode::NOT_FOUND);
    assert_eq!(viewer.access(note.page_id).await, Some(note_core::api::Access::View));
    // Dates must be real.
    let bad = owner.api.post::<DailyNote>(&format!("/api/workspaces/{ws}/daily-notes"), &serde_json::json!({ "date": "2026-02-30" })).await;
    assert!(bad.unwrap_err().0.is_client_error());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trashed_note_is_replaced_and_restoring_it_drops_its_date() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let first = daily_note(&owner, ws, "2026-11-01").await.unwrap().page_id;
    owner.trash(first).await.unwrap();

    let second = daily_note(&owner, ws, "2026-11-01").await.unwrap();
    assert!(second.created);
    assert_ne!(second.page_id, first);

    let restored = owner.restore(first).await.unwrap();
    assert_eq!((restored.deleted_at, restored.daily_date), (None, None));
    assert_eq!(owner.detail(second.page_id).await.unwrap().page.daily_date, Some(date("2026-11-01")));
    assert_eq!(daily_note(&owner, ws, "2026-11-01").await.unwrap().page_id, second.page_id);

    // Without a clash, a restored note keeps its date.
    let third = daily_note(&owner, ws, "2026-11-02").await.unwrap().page_id;
    owner.trash(third).await.unwrap();
    assert_eq!(owner.restore(third).await.unwrap().daily_date, Some(date("2026-11-02")));
    let found = daily_note(&owner, ws, "2026-11-02").await.unwrap();
    assert_eq!((found.page_id, found.created), (third, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trashed_daily_notes_page_is_replaced() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let old_note = daily_note(&owner, ws, "2026-12-24").await.unwrap().page_id;
    let old_root = owner.detail(old_note).await.unwrap().page.parent_id.unwrap();
    owner.trash(old_root).await.unwrap();

    let note = daily_note(&owner, ws, "2026-12-25").await.unwrap().page_id;
    let new_root = owner.detail(note).await.unwrap().page.parent_id.unwrap();
    assert_ne!(new_root, old_root);
    // The old date is free again too.
    let again = daily_note(&owner, ws, "2026-12-24").await.unwrap();
    assert!(again.created);

    // Restoring the old root keeps it as an ordinary page (and its clashing note too).
    let restored = owner.restore(old_root).await.unwrap();
    assert!(!restored.daily_root);
    assert_eq!(owner.detail(old_note).await.unwrap().page.daily_date, None);
    let roots: Vec<Id> = owner.tree(ws).await.pages.iter().filter(|p| p.daily_root && p.is_live()).map(|p| p.id).collect();
    assert_eq!(roots, vec![new_root]);
    assert_eq!(daily_note(&owner, ws, "2026-12-24").await.unwrap().page_id, again.page_id);
}

// ---------------------------------------------------------------------------
// Health
// ---------------------------------------------------------------------------

fn sleep_entry(day: &str) -> HealthInput {
    HealthInput {
        date: date(day),
        note: "Slept well".into(),
        data: HealthData::Sleep(SleepData { bed_at: instant(&format!("{}T23:00:00Z", date(day).pred_opt().unwrap())), wake_at: instant(&format!("{day}T07:00:00Z")), quality: Some(4) }),
    }
}

fn meal_entry(day: &str, description: &str, calories: Option<i64>) -> HealthInput {
    HealthInput {
        date: date(day),
        note: String::new(),
        data: HealthData::Meal(MealData { meal: MealType::Lunch, description: description.into(), calories, protein_g: Some(20), items: vec![] }),
    }
}

fn workout_entry(day: &str, activity: &str) -> HealthInput {
    HealthInput {
        date: date(day),
        note: String::new(),
        data: HealthData::Workout(WorkoutData { activity: activity.into(), duration_sec: 2400, distance_km: Some(8.0), intensity: Intensity::High, calories: None }),
    }
}

async fn log(user: &User, ws: Id, input: &HealthInput) -> ApiResult<HealthEntry> {
    user.api.post(&format!("/api/workspaces/{ws}/health"), input).await
}

async fn update_entry(user: &User, id: Id, input: &HealthInput) -> ApiResult<HealthEntry> {
    user.api.patch(&format!("/api/health/{id}"), input).await
}

async fn delete_entry(user: &User, id: Id) -> ApiResult<()> {
    user.api.delete(&format!("/api/health/{id}")).await
}

async fn entries(user: &User, ws: Id, from: &str, to: &str) -> ApiResult<Vec<HealthEntry>> {
    user.api.get_query(&format!("/api/workspaces/{ws}/health"), &[("from", from), ("to", to)]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn editors_log_entries_and_every_member_sees_them() {
    let server = Server::start().await;
    let (owner, editor, editor2, viewer, _) = team(&server).await;
    let ws = owner.ws;
    let sleep = log(&editor, ws, &sleep_entry("2026-10-09")).await.unwrap();
    assert_eq!((sleep.user_id, sleep.workspace_id, sleep.note.as_str()), (editor.id(), ws, "Slept well"));
    log(&editor, ws, &meal_entry("2026-10-09", "Salad", Some(450))).await.unwrap();
    let run = log(&editor2, ws, &workout_entry("2026-10-10", "Run")).await.unwrap();
    log(&owner, ws, &workout_entry("2026-10-11", "Swim")).await.unwrap();

    // By date (entries of the same date in the order they were logged).
    let listed = entries(&viewer, ws, "2026-10-09", "2026-10-10").await.unwrap();
    let mut first_day: Vec<&str> = listed[..2].iter().map(|e| e.data.kind().as_str()).collect();
    first_day.sort();
    assert_eq!(first_day, vec!["meal", "sleep"]);
    assert!(listed[..2].iter().all(|e| e.date == date("2026-10-09")));
    assert_eq!(listed.len(), 3);
    assert_eq!(listed[2], run);
    let narrow = entries(&owner, ws, "2026-10-10", "2026-10-10").await.unwrap();
    assert_eq!(narrow.iter().map(|e| e.id).collect::<Vec<_>>(), vec![run.id]);
    assert!(entries(&owner, ws, "2026-10-12", "2026-10-31").await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn viewers_cannot_log_and_outsiders_cannot_see() {
    let server = Server::start().await;
    let (owner, editor, _, viewer, outsider) = team(&server).await;
    let ws = owner.ws;
    let entry = log(&editor, ws, &meal_entry("2026-10-09", "Soup", None)).await.unwrap();
    expect_status(log(&viewer, ws, &meal_entry("2026-10-09", "Nope", None)).await, StatusCode::FORBIDDEN);
    expect_status(entries(&outsider, ws, "2026-01-01", "2026-12-31").await, StatusCode::NOT_FOUND);
    expect_status(log(&outsider, ws, &meal_entry("2026-10-09", "Nope", None)).await, StatusCode::NOT_FOUND);
    expect_status(update_entry(&outsider, entry.id, &meal_entry("2026-10-09", "Hacked", None)).await, StatusCode::NOT_FOUND);
    expect_status(delete_entry(&outsider, entry.id).await, StatusCode::NOT_FOUND);
    assert_eq!(entries(&viewer, ws, "2026-10-09", "2026-10-09").await.unwrap(), vec![entry]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_author_edits_and_the_author_or_an_owner_deletes() {
    let server = Server::start().await;
    let (owner, editor, editor2, viewer, _) = team(&server).await;
    let ws = owner.ws;
    let mine = log(&editor, ws, &meal_entry("2026-10-09", "Soup", Some(300))).await.unwrap();

    for other in [&editor2, &owner] {
        let message = expect_status(update_entry(other, mine.id, &meal_entry("2026-10-09", "Hacked", None)).await, StatusCode::FORBIDDEN);
        assert_eq!(message, "You can only change your own entries");
    }
    expect_status(update_entry(&viewer, mine.id, &meal_entry("2026-10-09", "Hacked", None)).await, StatusCode::FORBIDDEN);
    let edited = update_entry(&editor, mine.id, &meal_entry("2026-10-10", "Soup and bread", Some(600))).await.unwrap();
    assert_eq!((edited.id, edited.user_id, edited.date), (mine.id, editor.id(), date("2026-10-10")));
    assert!(matches!(&edited.data, HealthData::Meal(m) if m.description == "Soup and bread" && m.calories == Some(600)));
    // An entry keeps its kind.
    expect_status(update_entry(&editor, mine.id, &workout_entry("2026-10-10", "Run")).await, StatusCode::BAD_REQUEST);

    expect_status(delete_entry(&editor2, mine.id).await, StatusCode::FORBIDDEN);
    expect_status(delete_entry(&viewer, mine.id).await, StatusCode::FORBIDDEN);
    delete_entry(&owner, mine.id).await.unwrap();
    expect_status(delete_entry(&owner, mine.id).await, StatusCode::NOT_FOUND);
    expect_status(update_entry(&editor, mine.id, &meal_entry("2026-10-10", "Gone", None)).await, StatusCode::NOT_FOUND);

    let again = log(&editor, ws, &workout_entry("2026-10-10", "Walk")).await.unwrap();
    delete_entry(&editor, again.id).await.unwrap();
    // Once demoted to viewer, even one's own entries stay as they are.
    let kept = log(&editor, ws, &workout_entry("2026-10-11", "Walk")).await.unwrap();
    let _: () = owner.api.patch(&format!("/api/workspaces/{ws}/members/{}", editor.id()), &note_core::api::UpdateMember { role: Role::Viewer }).await.unwrap();
    expect_status(update_entry(&editor, kept.id, &workout_entry("2026-10-11", "Run")).await, StatusCode::FORBIDDEN);
    expect_status(delete_entry(&editor, kept.id).await, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn entries_are_checked() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let bad_request = StatusCode::BAD_REQUEST;

    let mut sleep = sleep_entry("2026-10-09");
    if let HealthData::Sleep(s) = &mut sleep.data {
        s.wake_at = instant("2026-10-08T22:00:00Z");
    }
    expect_status(log(&owner, ws, &sleep).await, bad_request);
    let mut sleep = sleep_entry("2026-10-09");
    if let HealthData::Sleep(s) = &mut sleep.data {
        s.quality = Some(6);
    }
    expect_status(log(&owner, ws, &sleep).await, bad_request);
    let mut long_note = sleep_entry("2026-10-09");
    long_note.note = "x".repeat(1001);
    expect_status(log(&owner, ws, &long_note).await, bad_request);
    let changes: [fn(&mut WorkoutData); 5] = [
        |w: &mut WorkoutData| w.duration_sec = 0,
        |w: &mut WorkoutData| w.distance_km = Some(0.0),
        |w: &mut WorkoutData| w.distance_km = Some(0.001),
        |w: &mut WorkoutData| w.activity = "  ".into(),
        |w: &mut WorkoutData| w.duration_sec = 86_401,
    ];
    for change in changes {
        let mut workout = workout_entry("2026-10-10", "Run");
        if let HealthData::Workout(w) = &mut workout.data {
            change(w);
        }
        expect_status(log(&owner, ws, &workout).await, bad_request);
    }
    expect_status(log(&owner, ws, &meal_entry("2026-10-09", "", None)).await, bad_request);
    expect_status(log(&owner, ws, &meal_entry("2026-10-09", "Feast", Some(10_001))).await, bad_request);
    assert!(entries(&owner, ws, "2026-01-01", "2026-12-31").await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_keep_their_distance_to_the_hundredth_and_time_to_the_second() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let mut run = workout_entry("2026-10-10", "Run");
    if let HealthData::Workout(w) = &mut run.data {
        w.duration_sec = 1531;
        w.distance_km = Some(5.004);
    }
    let saved = log(&owner, ws, &run).await.unwrap();
    assert!(matches!(&saved.data, HealthData::Workout(w) if w.duration_sec == 1531 && w.distance_km == Some(5.0)));
    if let HealthData::Workout(w) = &mut run.data {
        w.duration_sec = 3723;
        w.distance_km = Some(10.55);
    }
    let updated = update_entry(&owner, saved.id, &run).await.unwrap();
    assert!(matches!(&updated.data, HealthData::Workout(w) if w.duration_sec == 3723 && w.distance_km == Some(10.55)));
}

async fn create_food(user: &User, ws: Id, input: &FoodInput) -> ApiResult<Food> {
    user.api.post(&format!("/api/workspaces/{ws}/foods"), input).await
}

fn food(name: &str, serving: f64, kcal: f64, protein: Option<f64>) -> FoodInput {
    FoodInput { name: name.into(), brand: String::new(), unit: FoodUnit::G, serving_amount: serving, nutrients: Nutrients { kcal, protein, ..Default::default() } }
}

#[tokio::test(flavor = "multi_thread")]
async fn meals_made_of_foods_store_the_totals_of_their_foods() {
    let server = Server::start().await;
    let (owner, editor, _, _, _) = team(&server).await;
    let ws = owner.ws;
    let chicken = create_food(&editor, ws, &food("Meal chicken", 110.0, 100.4, Some(20.9))).await.unwrap();
    let ramen = create_food(&editor, ws, &food("Meal ramen", 97.0, 350.0, Some(9.0))).await.unwrap();
    let items = vec![note_core::health::item_from_food(&chicken, None), note_core::health::item_from_food(&ramen, None)];

    let meal = HealthInput {
        date: date("2026-10-11"),
        note: String::new(),
        data: HealthData::Meal(MealData { meal: MealType::Dinner, description: String::new(), calories: Some(1), protein_g: Some(1), items: items.clone() }),
    };
    let saved = log(&editor, ws, &meal).await.unwrap();
    let HealthData::Meal(m) = &saved.data else { panic!("a meal") };
    assert_eq!((m.calories, m.protein_g, m.description.as_str()), (Some(450), Some(32), "Meal chicken, Meal ramen"));
    assert_eq!(m.items.len(), 2);

    // Deleting a food leaves the meal's copy alone.
    let _: () = editor.api.delete(&format!("/api/foods/{}", chicken.id)).await.unwrap();
    let again = HealthInput { note: "after delete".into(), data: HealthData::Meal(MealData { calories: None, protein_g: None, ..m.clone() }), ..meal.clone() };
    let updated = update_entry(&editor, saved.id, &again).await.unwrap();
    let HealthData::Meal(m) = &updated.data else { panic!("a meal") };
    assert_eq!(m.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), vec!["Meal chicken", "Meal ramen"]);
    assert_eq!(m.calories, Some(450));

    // Totals over 10,000 kcal are refused with a clear message.
    let pizza = note_core::api::MealItem {
        food_id: None,
        name: "Pizza".into(),
        brand: String::new(),
        unit: FoodUnit::G,
        amount: 8470.0,
        per100: Nutrients { kcal: 230.2, protein: Some(12.0), ..Default::default() },
    };
    let huge = HealthInput { data: HealthData::Meal(MealData { meal: MealType::Dinner, description: "Pizza".into(), calories: None, protein_g: None, items: vec![pizza] }), ..meal };
    assert_eq!(expect_status(log(&editor, ws, &huge).await, StatusCode::BAD_REQUEST), "A meal can be at most 10,000 kcal");

    // Without foods, typed calories are kept.
    let typed = log(&editor, ws, &meal_entry("2026-10-11", "Salad", Some(600))).await.unwrap();
    let updated = update_entry(&editor, typed.id, &HealthInput { note: "edited".into(), ..meal_entry("2026-10-11", "Salad", Some(600)) }).await.unwrap();
    assert!(matches!(&updated.data, HealthData::Meal(m) if m.calories == Some(600)));
}

#[tokio::test(flavor = "multi_thread")]
async fn workout_days_are_the_callers_own() {
    let server = Server::start().await;
    let (owner, editor, editor2, _, outsider) = team(&server).await;
    let ws = owner.ws;
    let today = Utc::now().date_naive();
    let day = |ago: i64| (today - chrono::Duration::days(ago)).to_string();
    for ago in [1, 0, 0] {
        log(&editor, ws, &workout_entry(&day(ago), "Walk")).await.unwrap();
    }
    log(&editor, ws, &workout_entry(&day(500), "Ancient")).await.unwrap();
    log(&editor, ws, &meal_entry(&day(2), "Not a workout", None)).await.unwrap();
    log(&editor2, ws, &workout_entry(&day(3), "Theirs")).await.unwrap();

    let days: Vec<NaiveDate> = editor.api.get(&format!("/api/workspaces/{ws}/workout-days")).await.unwrap();
    assert_eq!(days, vec![today - chrono::Duration::days(1), today]);
    let theirs: Vec<NaiveDate> = editor2.api.get(&format!("/api/workspaces/{ws}/workout-days")).await.unwrap();
    assert_eq!(theirs, vec![today - chrono::Duration::days(3)]);
    let none: Vec<NaiveDate> = owner.api.get(&format!("/api/workspaces/{ws}/workout-days")).await.unwrap();
    assert!(none.is_empty());
    expect_status(outsider.api.get::<Vec<NaiveDate>>(&format!("/api/workspaces/{ws}/workout-days")).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn health_changes_are_announced_to_the_members() {
    let server = Server::start().await;
    let (owner, editor, _, viewer, outsider) = team(&server).await;
    let ws = owner.ws;
    let mut viewer_live = server.live(&viewer).await;
    let mut outsider_live = server.live(&outsider).await;
    let topic = Topic::Health { workspace: ws };

    let entry = log(&editor, ws, &meal_entry("2026-10-09", "Soup", None)).await.unwrap();
    viewer_live.invalidated(topic.clone()).await;
    update_entry(&editor, entry.id, &meal_entry("2026-10-09", "Stew", None)).await.unwrap();
    viewer_live.invalidated(topic.clone()).await;
    delete_entry(&owner, entry.id).await.unwrap();
    viewer_live.invalidated(topic.clone()).await;
    outsider_live.not_invalidated(topic).await;
}

// ---------------------------------------------------------------------------
// Foods
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn members_read_the_foods_and_editors_change_any_of_them() {
    let server = Server::start().await;
    let (owner, editor, _, viewer, outsider) = team(&server).await;
    let ws = owner.ws;
    let foods_of = |user: &User| {
        let path = format!("/api/workspaces/{ws}/foods");
        let api = user.api.clone();
        async move { api.get::<Vec<Food>>(&path).await }
    };
    assert_eq!(foods_of(&viewer).await.unwrap().len(), 11);
    expect_status(foods_of(&outsider).await, StatusCode::NOT_FOUND);

    let mut viewer_live = server.live(&viewer).await;
    let kimchi = create_food(&owner, ws, &FoodInput { brand: "  Mom's ".into(), ..food("  Kimchi ", 50.0, 20.0, Some(1.1)) }).await.unwrap();
    assert_eq!((kimchi.name.as_str(), kimchi.brand.as_str(), kimchi.created_by, kimchi.workspace_id), ("Kimchi", "Mom's", Some(owner.id()), ws));
    assert_eq!(kimchi.nutrients, Nutrients { kcal: 20.0, protein: Some(1.1), ..Default::default() });
    viewer_live.invalidated(Topic::Foods { workspace: ws }).await;
    let listed = foods_of(&viewer).await.unwrap();
    assert_eq!(listed.len(), 12);
    assert!(listed.contains(&kimchi));

    // Any editor changes any food; viewers can't.
    let updated: Food = editor.api.patch(&format!("/api/foods/{}", kimchi.id), &food("Kimchi", 80.0, 20.0, Some(1.1))).await.unwrap();
    assert_eq!((updated.serving_amount, updated.created_by), (80.0, Some(owner.id())));
    expect_status(create_food(&viewer, ws, &food("Viewer kimchi", 50.0, 20.0, None)).await, StatusCode::FORBIDDEN);
    expect_status(viewer.api.patch::<Food>(&format!("/api/foods/{}", kimchi.id), &food("Hacked", 1.0, 1.0, None)).await, StatusCode::FORBIDDEN);
    expect_status(viewer.api.delete::<()>(&format!("/api/foods/{}", kimchi.id)).await, StatusCode::FORBIDDEN);
    expect_status(outsider.api.delete::<()>(&format!("/api/foods/{}", kimchi.id)).await, StatusCode::NOT_FOUND);
    expect_status(create_food(&outsider, ws, &food("Outsider kimchi", 50.0, 20.0, None)).await, StatusCode::NOT_FOUND);
    expect_status(editor.api.delete::<()>(&format!("/api/foods/{}", Id::new_v4())).await, StatusCode::NOT_FOUND);
    // The seeded foods too.
    let seeded = listed.iter().find(|f| f.created_by.is_none()).unwrap();
    let _: () = editor.api.delete(&format!("/api/foods/{}", seeded.id)).await.unwrap();
    let _: () = editor.api.delete(&format!("/api/foods/{}", kimchi.id)).await.unwrap();
    assert_eq!(foods_of(&owner).await.unwrap().len(), 10);
    // Each workspace has its own list.
    let other = owner.workspace("Other").await;
    let others: Vec<Food> = owner.api.get(&format!("/api/workspaces/{other}/foods")).await.unwrap();
    assert_eq!(others.len(), 11);
}

#[tokio::test(flavor = "multi_thread")]
async fn foods_are_checked() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let bad_request = StatusCode::BAD_REQUEST;
    for input in [
        food("", 50.0, 20.0, None),
        food(&"x".repeat(101), 50.0, 20.0, None),
        food("Zero serving", 0.0, 20.0, None),
        food("Huge serving", 10_001.0, 20.0, None),
        food("Too many kcal", 50.0, 10_001.0, None),
        food("Negative", 50.0, -1.0, None),
        food("Negative protein", 50.0, 20.0, Some(-1.0)),
        FoodInput { brand: "y".repeat(101), ..food("Long brand", 50.0, 20.0, None) },
    ] {
        expect_status(create_food(&owner, ws, &input).await, bad_request);
    }
    // Unknown units and missing kcal don't parse.
    let raw = serde_json::json!({ "name": "Ounces", "unit": "oz", "serving_amount": 1.0, "nutrients": { "kcal": 1.0 } });
    assert!(owner.api.post::<Food>(&format!("/api/workspaces/{ws}/foods"), &raw).await.unwrap_err().0.is_client_error());
    let raw = serde_json::json!({ "name": "No kcal", "unit": "g", "serving_amount": 1.0, "nutrients": { "protein": 1.0 } });
    assert!(owner.api.post::<Food>(&format!("/api/workspaces/{ws}/foods"), &raw).await.unwrap_err().0.is_client_error());
    let foods: Vec<Food> = owner.api.get(&format!("/api/workspaces/{ws}/foods")).await.unwrap();
    assert_eq!(foods.len(), 11);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_editor_of_a_shared_daily_notes_page_may_restore_a_note_and_clears_its_date() {
    let server = Server::start().await;
    let a = server.signup("a@example.com").await;
    let b = server.signup("b@example.com").await;
    let note = daily_note(&a, a.ws, "2030-05-05").await.unwrap().page_id;
    let root = a.detail(note).await.unwrap().page.parent_id.unwrap();
    a.share(root, b.email(), ShareRole::Editor).await;
    a.trash(note).await.unwrap();
    let replacement = daily_note(&a, a.ws, "2030-05-05").await.unwrap();
    assert!(replacement.created);

    let restored = b.restore(note).await.unwrap();
    assert_eq!((restored.deleted_at, restored.daily_date, restored.parent_id), (None, None, Some(root)));
    // The note is still A's, and A's lookup still finds the replacement.
    assert_eq!(restored.created_by, Some(a.id()));
    assert_eq!(daily_note(&a, a.ws, "2030-05-05").await.unwrap().page_id, replacement.page_id);
    // B can't make daily notes in A's workspace.
    expect_status(daily_note(&b, a.ws, "2030-05-05").await, StatusCode::NOT_FOUND);
}
