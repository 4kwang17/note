//! Drives the calendar headlessly (with the built-in server): seeds events, health entries
//! and daily notes, creates an event through the dialog, drags one to another day, and
//! saves screenshots of the month, week, day panel and dialog in light, dark and narrow
//! windows: `cargo test -p note-app --test calendar_screens -- --nocapture`. Set
//! `NOTES_SCREENS` to choose where the PNGs go.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, NaiveDate, NaiveTime, TimeDelta};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::net::Api;
use note_app::prefs::{CalendarMode, ServerChoice};
use note_core::api::{
    AuthResponse, CalendarEvent, CreateInvite, CreatePage, DailyNote, EventColor, EventInput, HealthData, HealthEntry, HealthInput, Id, Intensity, Invite, Me, MealData, MealType, OpenDailyNote, Page,
    Role, SignupRequest, SleepData, WorkoutData, Workspace,
};
use note_core::calendar::{CalendarView, local_instant, range_instants, visible_range};

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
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

fn settled(st: &State) -> bool {
    st.ui.calendar.is_settled()
}

fn at(day: NaiveDate, h: u32, m: u32) -> chrono::DateTime<chrono::Utc> {
    local_instant(day, NaiveTime::from_hms_opt(h, m, 0).unwrap(), &Local)
}

fn timed(title: &str, day: NaiveDate, (h1, m1): (u32, u32), (h2, m2): (u32, u32), color: EventColor, page: Option<Id>) -> EventInput {
    let end_day = if (h2, m2) < (h1, m1) { day + TimeDelta::days(1) } else { day };
    EventInput { title: title.into(), all_day: false, starts_at: Some(at(day, h1, m1)), ends_at: Some(at(end_day, h2, m2)), start_date: None, end_date: None, page_id: page, color }
}

fn all_day(title: &str, start: NaiveDate, end: NaiveDate, color: EventColor) -> EventInput {
    EventInput { title: title.into(), all_day: true, starts_at: None, ends_at: None, start_date: Some(start), end_date: Some(end), page_id: None, color }
}

fn workout(date: NaiveDate, activity: &str, minutes: i64, km: Option<f64>) -> HealthInput {
    HealthInput {
        date,
        note: String::new(),
        data: HealthData::Workout(WorkoutData { activity: activity.into(), duration_sec: minutes * 60, distance_km: km, intensity: Intensity::Medium, calories: None }),
    }
}

fn sleep(date: NaiveDate, hours: i64) -> HealthInput {
    let wake = at(date, 7, 0);
    HealthInput { date, note: String::new(), data: HealthData::Sleep(SleepData { bed_at: wake - TimeDelta::hours(hours), wake_at: wake, quality: Some(4) }) }
}

fn meal(date: NaiveDate, meal: MealType, what: &str, kcal: i64) -> HealthInput {
    HealthInput { date, note: String::new(), data: HealthData::Meal(MealData { meal, description: what.into(), calories: Some(kcal), protein_g: None, items: Vec::new() }) }
}

/// Points at the centre of the first widget with this accessibility label.
fn center_of(h: &Harness<'_, NotesApp>, label: &str) -> egui::Pos2 {
    h.query_all_by_label(label).next().unwrap_or_else(|| panic!("no widget labelled {label:?}")).rect().center()
}

/// Presses at `from` and moves to `to` in steps, holding the button.
fn drag_over(h: &mut Harness<'_, NotesApp>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run_steps(2);
    h.drag_at(from);
    h.run_steps(2);
    for k in 1..=8 {
        h.hover_at(from + (to - from) * (k as f32 / 8.0));
        h.run_steps(1);
    }
    h.run_steps(2);
}

#[test]
fn calendar() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1280.0, 820.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));

    // Choi signs up on the built-in server.
    let (api, ws) = {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().expect("local server");
        let api = st.net.api.clone();
        let req = SignupRequest { email: "choi@example.com".into(), password: "correct horse".into(), name: "Choi".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
        api.set_token(Some(auth.token));
        st.prefs.server = ServerChoice::Local;
        let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
        let ws = me.workspaces[0].id;
        st.signed_in(me);
        (api, ws)
    };
    wait(&mut h, "the first page", |st| st.editor.as_ref().is_some_and(|e| e.synced) && st.tree_loaded);
    let rt = h.state().state.net.rt.clone();
    let first_page = h.state().state.editor.as_ref().map(|e| e.page_id);

    // Mina joins and logs her day.
    let mina = Api::new();
    mina.set_base(&api.base());
    let invite: Invite = rt.block_on(api.post(&format!("/api/workspaces/{ws}/invites"), &CreateInvite { role: Role::Editor, email: None })).expect("invite");
    let req = SignupRequest { email: "mina@example.com".into(), password: "correct horse".into(), name: "Mina".into() };
    let auth: AuthResponse = rt.block_on(mina.post("/api/auth/signup", &req)).expect("signup mina");
    mina.set_token(Some(auth.token));
    let _: Workspace = rt.block_on(mina.post(&format!("/api/invites/{}/accept", invite.token), &())).expect("accept");

    wait(&mut h, "Mina among the members", |st| st.members.len() == 2);

    let today = Local::now().date_naive();
    let day = |n: i64| today + TimeDelta::days(n);
    let monday = today - TimeDelta::days(today.weekday().num_days_from_monday().into());
    let log = |who: &Api, input: HealthInput| {
        let _: HealthEntry = rt.block_on(who.post(&format!("/api/workspaces/{ws}/health"), &input)).expect("log");
    };
    for input in [
        sleep(today, 8),
        meal(today, MealType::Breakfast, "Oatmeal with berries", 380),
        meal(today, MealType::Lunch, "Bibimbap", 640),
        workout(today, "Yoga", 30, None),
        sleep(day(-1), 7),
        meal(day(-3), MealType::Dinner, "Ramen", 720),
    ] {
        log(&mina, input);
    }
    // Choi's workouts make a three-day streak.
    for input in [workout(today, "Walk", 95, Some(7.0)), workout(day(-1), "Run", 28, Some(5.0)), workout(day(-2), "Swim", 45, None), workout(day(-6), "Walk", 120, Some(10.0)), sleep(today, 7)] {
        log(&api, input);
    }

    // Events.
    let event = |input: EventInput| -> CalendarEvent { rt.block_on(api.post(&format!("/api/workspaces/{ws}/events"), &input)).expect("event") };
    event(EventInput { page_id: first_page, ..all_day("Team offsite", day(1), day(3), EventColor::Violet) });
    event(all_day("Conference", monday + TimeDelta::days(12), monday + TimeDelta::days(15), EventColor::Blue));
    event(all_day("Mina's birthday", day(6), day(6), EventColor::Rose));
    event(timed("Standup", today, (9, 30), (10, 0), EventColor::Blue, first_page));
    event(timed("1:1 with Mina", today, (9, 45), (10, 30), EventColor::Rose, None));
    event(timed("Design review", today, (10, 0), (11, 30), EventColor::Green, None));
    event(timed("Focus time", today, (14, 0), (16, 0), EventColor::Default, None));
    let lunch = event(timed("Lunch with Alex", day(1), (12, 0), (13, 0), EventColor::Orange, None));
    event(timed("Gym", day(-1), (7, 0), (8, 0), EventColor::Default, None));
    event(timed("Late flight", day(2), (22, 0), (1, 30), EventColor::Violet, None));
    // Mina links an event to her private page: Choi sees "Private page".
    let private: Page = rt.block_on(mina.post("/api/pages", &CreatePage { workspace_id: ws, title: "Mina's notes".into(), ..Default::default() })).expect("page");
    let _: CalendarEvent = rt.block_on(mina.post(&format!("/api/workspaces/{ws}/events"), &timed("Sync with Mina", today, (16, 30), (17, 0), EventColor::Violet, Some(private.id)))).expect("event");
    for (k, title) in ["Planning", "Hiring sync", "Retro", "Coffee chat", "Board prep"].iter().enumerate() {
        event(timed(title, day(-3), (9 + 2 * k as u32, 0), (10 + 2 * k as u32, 0), EventColor::ALL[k % 6], None));
    }

    // Daily notes for today and three days ago.
    for date in [today, day(-3)] {
        let _: DailyNote = rt.block_on(api.post(&format!("/api/workspaces/{ws}/daily-notes"), &OpenDailyNote { date })).expect("daily note");
    }
    h.state_mut().state.load_tree(false);
    wait(&mut h, "the daily notes", |st| st.pages.values().filter(|p| p.daily_date.is_some()).count() == 2);

    // Month.
    h.state_mut().state.navigate(Route::Calendar);
    wait(&mut h, "the month's events", |st| settled(st) && st.ui.calendar.events().iter().any(|e| e.title == "Lunch with Alex"));
    shot(&mut h, "cal-01-month");

    // The day panel.
    h.state_mut().state.ui.calendar.select(Some(today));
    h.run_steps(4);
    shot(&mut h, "cal-02-month-panel");

    // Its quick "Sleep" button logs sleep on that day, in place.
    {
        use egui_kittest::kittest::Queryable;
        h.get(egui_kittest::kittest::by().role(egui::accesskit::Role::Button).label_contains("Sleep")).click();
    }
    h.run_steps(4);
    let opened = h.state().state.ui.health.log_dialog().map(|(k, d, editing)| (k, d.to_owned(), editing));
    assert_eq!(opened, Some((note_core::api::HealthKind::Sleep, today.format("%Y-%m-%d").to_string(), false)), "the log dialog opens for the day");
    shot(&mut h, "cal-02b-log-sleep");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().state.ui.health.log_dialog().is_none(), "Esc closes it");

    // The event dialog of a linked event.
    let standup = h.state().state.ui.calendar.events().iter().find(|e| e.title == "Standup").map(|e| e.id).expect("standup");
    h.state_mut().state.ui.calendar.open_event(standup);
    h.run_steps(4);
    shot(&mut h, "cal-03-edit-dialog");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!h.state().state.ui.calendar.dialog_open(), "Esc closes the dialog");

    // A new event typed into the dialog, saved with Enter.
    h.state_mut().state.ui.calendar.new_event(day(2), None);
    h.run_steps(3);
    for c in "Write the report".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.run_steps(2);
    shot(&mut h, "cal-04-new-dialog");
    h.get_by_label("Linked page").click();
    h.run_steps(4);
    shot(&mut h, "cal-05-page-picker");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.query_all_by_label(&day(2).format("%a, %b %-d, %Y").to_string()).next().expect("start date").click();
    h.run_steps(4);
    shot(&mut h, "cal-06-date-picker");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().state.ui.calendar.dialog_open(), "Esc closes the popup, not the dialog");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Enter);
    wait(&mut h, "the new event", |st| settled(st) && !st.ui.calendar.dialog_open() && st.ui.calendar.events().iter().any(|e| e.title == "Write the report"));
    let report = h.state().state.ui.calendar.events().iter().find(|e| e.title == "Write the report").cloned().unwrap();
    assert_eq!(report.starts_at, Some(at(day(2), 9, 0)));
    assert_eq!(report.ends_at, Some(at(day(2), 10, 0)));

    // Drag "Lunch with Alex" one day on: same time, the next day.
    h.state_mut().state.ui.calendar.select(None);
    h.run_steps(3);
    let from = center_of(&h, "Lunch with Alex");
    let to = center_of(&h, &day(2).format("%A, %B %-d, %Y").to_string());
    drag_over(&mut h, from, to);
    shot(&mut h, "cal-07-dragging");
    h.drop_at(to);
    h.run_steps(3);
    wait(&mut h, "the move to be saved", settled);
    let (first, last) = visible_range(today, CalendarView::Month);
    let range = range_instants(first, last, &Local);
    let instant = |t: chrono::DateTime<chrono::Utc>| note_app::ui::search::encode_query(&t.to_rfc3339());
    let path = format!("/api/workspaces/{ws}/events?first_day={first}&last_day={last}&from={}&to={}", instant(range.from), instant(range.to));
    let saved: Vec<CalendarEvent> = rt.block_on(api.get(&path)).expect("events");
    let moved = saved.iter().find(|e| e.id == lunch.id).expect("lunch");
    assert_eq!(moved.starts_at, Some(at(day(2), 12, 0)), "the drag kept the time and moved the day");
    assert_eq!(moved.ends_at, Some(at(day(2), 13, 0)));

    // Keys: Esc closes the day panel, W and M switch the view.
    h.state_mut().state.ui.calendar.select(Some(today));
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().state.ui.calendar.selected(), None, "Esc closes the day panel");
    h.key_press(egui::Key::W);
    h.run_steps(2);
    assert_eq!(h.state().state.prefs.calendar_mode, CalendarMode::Week);
    h.key_press(egui::Key::M);
    h.run_steps(2);
    assert_eq!(h.state().state.prefs.calendar_mode, CalendarMode::Month);

    // Week.
    {
        let st = &mut h.state_mut().state;
        st.prefs.calendar_mode = CalendarMode::Week;
        st.ui.calendar.select(None);
    }
    wait(&mut h, "the week's events", settled);
    shot(&mut h, "cal-08-week");
    h.state_mut().state.ui.calendar.select(Some(today));
    h.run_steps(4);
    shot(&mut h, "cal-09-week-panel");

    // Dark.
    {
        let st = &mut h.state_mut().state;
        st.prefs.theme = note_app::theme::ThemePref::Dark;
        st.apply_theme();
    }
    h.run_steps(4);
    shot(&mut h, "cal-10-dark-week");
    {
        let st = &mut h.state_mut().state;
        st.prefs.calendar_mode = CalendarMode::Month;
    }
    wait(&mut h, "the month again", settled);
    shot(&mut h, "cal-11-dark-month");
    h.state_mut().state.ui.calendar.open_event(standup);
    h.run_steps(4);
    shot(&mut h, "cal-12-dark-dialog");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);

    // A narrow window: the day panel becomes a sheet.
    {
        let st = &mut h.state_mut().state;
        st.prefs.theme = note_app::theme::ThemePref::Light;
        st.apply_theme();
    }
    h.set_size(egui::vec2(800.0, 700.0));
    h.run_steps(4);
    shot(&mut h, "cal-13-narrow-month");
    {
        let st = &mut h.state_mut().state;
        st.prefs.calendar_mode = CalendarMode::Week;
    }
    wait(&mut h, "the narrow week", settled);
    shot(&mut h, "cal-14-narrow-week");
    h.set_size(egui::vec2(640.0, 560.0));
    h.state_mut().state.prefs.calendar_mode = CalendarMode::Month;
    wait(&mut h, "the smallest month", settled);
    shot(&mut h, "cal-15-smallest");

    // A viewer gets no "+ Event", and a read-only dialog.
    {
        let st = &mut h.state_mut().state;
        if let Some(w) = st.workspaces.iter_mut().find(|w| w.id == ws) {
            w.role = Role::Viewer;
        }
        st.prefs.calendar_mode = CalendarMode::Month;
    }
    h.set_size(egui::vec2(1280.0, 820.0));
    wait(&mut h, "the viewer's month", settled);
    shot(&mut h, "cal-16-viewer-month");
    h.state_mut().state.ui.calendar.open_event(standup);
    h.run_steps(4);
    shot(&mut h, "cal-17-viewer-dialog");
    h.state_mut().state.shutdown();
}
