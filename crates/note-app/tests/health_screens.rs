//! Drives the Health view headlessly (with the built-in server and two weeks of realistic
//! data from two members) through every tab and dialog, in light, dark and a narrow
//! window, and saves screenshots: `cargo test -p note-app --test health_screens --
//! --nocapture`. Set `NOTES_SCREENS` to choose where the PNGs go.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{Days, Local, NaiveDate, NaiveTime};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::net::{Api, LiveStatus};
use note_app::prefs::ServerChoice;
use note_app::ui::health::{self, Tab};
use note_core::api::{
    AuthResponse, CreateInvite, Food, FoodInput, FoodUnit, HealthData, HealthEntry, HealthInput, HealthKind, Id, Intensity, Invite, Me, MealData, MealItem, MealType, Nutrients, Role as WsRole,
    SignupRequest, SleepData, Workspace, WorkoutData,
};
use note_core::calendar::local_instant;
use note_core::health::item_from_food;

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

/// Lets in-flight requests land (e.g. the refetches after a burst of saves).
fn settle(h: &mut Harness<'_, NotesApp>) {
    for _ in 0..40 {
        h.step();
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn click(h: &mut Harness<'_, NotesApp>, label: &str) {
    // Dialogs settle their size over a few frames, and lists scroll: click where the
    // button ends up.
    h.run_steps(4);
    h.get_by_role_and_label(Role::Button, label).scroll_to_me();
    h.run_steps(4);
    h.get_by_role_and_label(Role::Button, label).click();
    h.run_steps(3);
}

/// Replaces the text of the field a caption labels.
fn fill(h: &mut Harness<'_, NotesApp>, label: &str, text: &str) {
    h.run_steps(4);
    h.get_by_label(label).focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text(text.to_owned()));
    h.run_steps(3);
}

fn type_text(h: &mut Harness<'_, NotesApp>, text: &str) {
    h.event(egui::Event::Text(text.to_owned()));
    h.run_steps(3);
}

// ---------------------------------------------------------------------------
// Seeding
// ---------------------------------------------------------------------------

fn signup(st: &State, email: &str, name: &str) -> (Api, AuthResponse) {
    let api = Api::new();
    api.set_base(&st.net.api.base());
    let req = SignupRequest { email: email.into(), password: "correct horse".into(), name: name.into() };
    let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
    api.set_token(Some(auth.token.clone()));
    (api, auth)
}

/// Invites `api`'s user into the workspace with `role`.
fn join(st: &State, owner: &Api, ws: Id, api: &Api, role: WsRole) {
    let invite: Invite = st.net.rt.block_on(owner.post(&format!("/api/workspaces/{ws}/invites"), &CreateInvite { role, email: None })).expect("invite");
    let _: Workspace = st.net.rt.block_on(api.post(&format!("/api/invites/{}/accept", invite.token), &())).expect("accept");
}

fn time(s: &str) -> NaiveTime {
    NaiveTime::parse_from_str(s, "%H:%M").unwrap()
}

fn sleep(day: NaiveDate, bed: &str, wake: &str, quality: Option<u8>) -> HealthInput {
    let (bed, wake) = (time(bed), time(wake));
    let bed_day = if bed > wake { day.pred_opt().unwrap() } else { day };
    HealthInput { date: day, note: String::new(), data: HealthData::Sleep(SleepData { bed_at: local_instant(bed_day, bed, &Local), wake_at: local_instant(day, wake, &Local), quality }) }
}

fn meal(day: NaiveDate, meal: MealType, description: &str, items: Vec<MealItem>, calories: Option<i64>, protein_g: Option<i64>) -> HealthInput {
    HealthInput { date: day, note: String::new(), data: HealthData::Meal(MealData { meal, description: description.into(), calories, protein_g, items }) }
}

fn workout(day: NaiveDate, activity: &str, duration_sec: i64, distance_km: Option<f64>, intensity: Intensity, calories: Option<i64>) -> HealthInput {
    HealthInput { date: day, note: String::new(), data: HealthData::Workout(WorkoutData { activity: activity.into(), duration_sec, distance_km, intensity, calories }) }
}

fn noted(mut input: HealthInput, note: &str) -> HealthInput {
    input.note = note.into();
    input
}

fn food(foods: &[Food], name: &str, amount: Option<f64>) -> MealItem {
    item_from_food(foods.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no food {name}")), amount)
}

/// Two weeks of nights, meals and workouts for the workspace owner ("You"), with a
/// workout every day for the last five days (but none yet today).
fn owner_log(today: NaiveDate, foods: &[Food]) -> Vec<HealthInput> {
    let mut log = Vec::new();
    let bed = ["23:10", "23:40", "00:15", "22:50", "23:30", "00:40", "23:05"];
    let wake = ["06:50", "07:10", "07:30", "06:40", "07:00", "08:10", "06:55"];
    let quality = [4, 3, 4, 5, 3, 2, 4];
    for d in 0..28u64 {
        let day = today - Days::new(d);
        let i = d as usize % 7;
        if d != 9 && d != 16 {
            let night = sleep(day, bed[i], wake[i], Some(quality[i]));
            log.push(if d == 1 { noted(night, "Woke up once around 3") } else { night });
        }
        if d < 14 {
            log.push(if d % 3 == 2 {
                meal(day, MealType::Breakfast, "Greek yogurt and berries", Vec::new(), Some(220), Some(15))
            } else {
                meal(day, MealType::Breakfast, "", vec![food(foods, "Boiled Egg (삶은 계란)", Some(120.0))], None, None)
            });
            log.push(if d % 2 == 0 {
                meal(day, MealType::Lunch, "", vec![food(foods, "마일드 가슴살", None), food(foods, "신라면 건면", None)], None, None)
            } else {
                meal(day, MealType::Lunch, "Bibimbap", Vec::new(), Some(620), Some(24))
            });
            if d >= 1 {
                log.push(match d % 3 {
                    0 => meal(day, MealType::Dinner, "", vec![food(foods, "순두부", None), food(foods, "순두부찌개 양념", None), food(foods, "대파 2쪽", Some(50.0))], None, None),
                    1 => noted(meal(day, MealType::Dinner, "", vec![food(foods, "차돌박이", None), food(foods, "Bean sprout (콩나물 한 주먹)", None)], None, None), "Late dinner with the team"),
                    _ => meal(day, MealType::Dinner, "Salmon poke bowl", Vec::new(), Some(680), Some(38)),
                });
            }
            if d % 4 == 1 {
                log.push(meal(day, MealType::Snack, "Banana", Vec::new(), Some(105), Some(1)));
            }
        }
        if (1..=20).contains(&d) && d != 6 && d != 13 {
            log.push(match d % 4 {
                1 => noted(workout(day, "Run", 1600, Some(5.0), Intensity::Medium, Some(350)), "Easy pace along the river"),
                3 => workout(day, "Run", 2310, Some(7.2), Intensity::High, Some(510)),
                0 => workout(day, "Walk", 2700, None, Intensity::Low, Some(160)),
                _ if d % 6 == 2 => workout(day, "요가", 1800, None, Intensity::Low, None),
                _ => workout(day, "Gym", 3600, None, Intensity::High, Some(420)),
            });
        }
    }
    log
}

/// A second member's fortnight: shorter nights, simpler meals, walks, runs and rides.
fn member_log(today: NaiveDate, foods: &[Food]) -> Vec<HealthInput> {
    let mut log = Vec::new();
    let bed = ["00:30", "01:00", "23:50", "00:10"];
    let wake = ["07:20", "07:45", "07:00", "07:30"];
    for d in 0..14u64 {
        let day = today - Days::new(d);
        let i = d as usize % 4;
        log.push(sleep(day, bed[i], wake[i], Some(if i.is_multiple_of(2) { 3 } else { 4 })));
        if d < 10 {
            log.push(meal(day, MealType::Breakfast, "Toast and coffee", Vec::new(), Some(320), Some(9)));
            log.push(meal(day, MealType::Lunch, "Kimchi fried rice", Vec::new(), Some(640), Some(18)));
            if d >= 1 {
                log.push(if d % 3 == 0 {
                    meal(day, MealType::Dinner, "Pizza night", vec![food(foods, "Large Pepperoni Lovers pizza (whole)", Some(212.0))], None, None)
                } else {
                    meal(day, MealType::Dinner, "Bibimbap", Vec::new(), Some(620), Some(24))
                });
            }
        }
        if d < 12 {
            log.push(match d % 3 {
                0 => workout(day, "러닝", 1880, Some(5.4), Intensity::Medium, Some(380)),
                1 => workout(day, "걷기", 3000, None, Intensity::Low, Some(180)),
                _ => workout(day, "Cycling", 4500, None, Intensity::Medium, Some(560)),
            });
        }
    }
    log
}

fn post_all(st: &State, api: &Api, ws: Id, log: Vec<HealthInput>) -> usize {
    let n = log.len();
    for input in log {
        let _: HealthEntry = st.net.rt.block_on(api.post(&format!("/api/workspaces/{ws}/health"), &input)).unwrap_or_else(|e| panic!("log {input:?}: {e}"));
    }
    n
}

fn set_theme(h: &mut Harness<'_, NotesApp>, dark: bool) {
    let st = &mut h.state_mut().state;
    st.prefs.theme = if dark { note_app::theme::ThemePref::Dark } else { note_app::theme::ThemePref::Light };
    st.apply_theme();
    h.run_steps(3);
}

fn set_tab(h: &mut Harness<'_, NotesApp>, tab: Tab) {
    h.state_mut().state.ui.health.set_tab(tab);
    h.run_steps(4);
}

fn own_id(st: &State) -> Id {
    st.me.as_ref().map(|m| m.id).expect("signed in")
}

#[test]
fn health_walkthrough() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1280.0, 820.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    let today = Local::now().date_naive();

    // The owner signs up on the built-in server; a member and a viewer join.
    let (ws, mina, viewer_token) = {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.prefs.theme = note_app::theme::ThemePref::Light;
        st.start_local().expect("local server");
        let (owner, auth) = signup(st, "choi@example.com", "Choi");
        st.net.api.set_token(Some(auth.token));
        st.prefs.server = ServerChoice::Local;
        let me: Me = st.net.rt.block_on(st.net.api.get("/api/me")).expect("me");
        let ws = me.workspaces[0].id;
        let (mina, _) = signup(st, "mina@example.com", "Mina");
        join(st, &owner, ws, &mina, WsRole::Editor);
        let (viewer, viewer_auth) = signup(st, "jun@example.com", "Jun");
        join(st, &owner, ws, &viewer, WsRole::Viewer);

        let foods: Vec<Food> = st.net.rt.block_on(owner.get(&format!("/api/workspaces/{ws}/foods"))).expect("foods");
        assert_eq!(foods.len(), 11, "a new workspace starts with the default foods");
        post_all(st, &owner, ws, owner_log(today, &foods));
        post_all(st, &mina, ws, member_log(today, &foods));
        st.signed_in(me);
        (ws, mina, viewer_auth.token)
    };
    wait(&mut h, "the workspace", |st| st.workspace == Some(ws) && st.tree_loaded && st.members.len() == 3 && st.live == LiveStatus::Connected);
    h.state_mut().state.navigate(Route::Health);
    wait(&mut h, "the health log", |st| st.ui.health.is_loaded() && !st.ui.health.entries().is_empty());
    settle(&mut h);
    {
        let st = &h.state().state;
        let entries = st.ui.health.entries();
        assert!(entries.iter().any(|e| e.user_id != own_id(st)), "everyone's entries show");
        assert!(entries.iter().all(|e| e.date >= today - Days::new(59)), "the first fetch covers 60 days");
        assert_eq!(st.ui.health.foods().len(), 11);
    }
    shot(&mut h, "h01-overview");

    // Another member's new entry and food arrive live.
    let swim: HealthEntry = {
        let st = &h.state().state;
        st.net.rt.block_on(mina.post(&format!("/api/workspaces/{ws}/health"), &workout(today, "Swim", 1800, None, Intensity::Medium, Some(300)))).expect("swim")
    };
    wait(&mut h, "the live entry", |st| st.ui.health.entries().iter().any(|e| e.id == swim.id));
    let tofu: Food = {
        let st = &h.state().state;
        let input = FoodInput { name: "Silken tofu".into(), brand: String::new(), unit: FoodUnit::G, serving_amount: 150.0, nutrients: Nutrients { kcal: 55.0, protein: Some(5.0), ..Default::default() } };
        st.net.rt.block_on(mina.post(&format!("/api/workspaces/{ws}/foods"), &input)).expect("tofu")
    };
    wait(&mut h, "the live food", |st| st.ui.health.foods().iter().any(|f| f.id == tofu.id));

    // A bar's value on hover.
    let chart = h.get_by_role_and_label(Role::Unknown, "Sleep per night").rect();
    h.hover_at(egui::pos2(chart.right() - 12.0, chart.bottom() - 30.0));
    h.run_steps(3);
    shot(&mut h, "h02-chart-hover");
    h.hover_at(egui::pos2(5.0, 5.0));

    // 30 days.
    click(&mut h, "30 days");
    shot(&mut h, "h03-overview-30-days");
    click(&mut h, "7 days");

    // The Log menu.
    click(&mut h, "Log");
    shot(&mut h, "h04-log-menu");
    click(&mut h, "Log sleep");
    assert!(h.state().state.ui.health.dialog_open());
    click(&mut h, "Cancel");

    // One member only, and that member's meals with day totals.
    h.get_by_label("Member: Everyone").click();
    h.run_steps(3);
    shot(&mut h, "h05-member-menu");
    click(&mut h, "Mina");
    shot(&mut h, "h06-overview-one-member");
    click(&mut h, "Diet");
    shot(&mut h, "h07-diet-one-member");
    h.get_by_label("Member: Mina").click();
    h.run_steps(3);
    click(&mut h, "Everyone");

    // The tabs.
    click(&mut h, "Sleep");
    assert_eq!(h.state().state.ui.health.tab(), Tab::Sleep);
    shot(&mut h, "h08-sleep");
    click(&mut h, "Diet");
    shot(&mut h, "h09-diet");
    click(&mut h, "Workouts");
    shot(&mut h, "h10-workouts");

    // Log a run for today: the streak toast follows.
    click(&mut h, "Log workout");
    assert!(h.state().state.ui.health.dialog_open());
    click(&mut h, "Run");
    fill(&mut h, "Duration", "26:40");
    fill(&mut h, "Distance (km)", "5.2");
    fill(&mut h, "Calories", "360");
    shot(&mut h, "h11-log-workout");
    click(&mut h, "Log");
    wait(&mut h, "the workout to save", |st| !st.ui.health.dialog_open());
    wait(&mut h, "the streak toast", |st| st.toasts.iter().any(|t| t.text.contains("streak")));
    {
        let st = &h.state().state;
        let me = own_id(st);
        assert!(
            st.ui.health.entries().iter().any(|e| e.user_id == me
                && e.date == today
                && matches!(&e.data, HealthData::Workout(w) if w.activity == "Run" && w.duration_sec == 1600 && w.distance_km == Some(5.2) && w.calories == Some(360))),
            "the run was logged"
        );
        let toast = st.toasts.iter().find(|t| t.text.contains("streak")).map(|t| t.text.clone()).unwrap_or_default();
        assert_eq!(toast, "🔥 6-day streak — nice!");
    }
    shot(&mut h, "h12-streak-toast");
    h.state_mut().state.toasts.clear();

    // A sleep with a mistake, then fixed (the problem goes once the field changes), logged
    // for a night that had none.
    click(&mut h, "Sleep");
    click(&mut h, "Log sleep");
    fill(&mut h, "Wake time", "7");
    click(&mut h, "Log");
    assert!(h.query_by_label("Enter the wake time as HH:MM").is_some());
    shot(&mut h, "h13-log-sleep-error");
    fill(&mut h, "Wake time", "06:45");
    assert!(h.query_by_label("Enter the wake time as HH:MM").is_none(), "editing clears the problem");
    fill(&mut h, "Bedtime", "23:20");
    let gap = today - Days::new(9);
    fill(&mut h, "Woke up on", &gap.format("%Y-%m-%d").to_string());
    click(&mut h, "Good");
    shot(&mut h, "h14-log-sleep");
    click(&mut h, "Log");
    wait(&mut h, "the sleep to save", |st| !st.ui.health.dialog_open());
    {
        let st = &h.state().state;
        let me = own_id(st);
        let night = st.ui.health.entries().iter().find(|e| e.user_id == me && e.date == gap && e.data.kind() == HealthKind::Sleep).expect("the night was logged");
        let HealthData::Sleep(s) = &night.data else { unreachable!() };
        assert_eq!((s.wake_at - s.bed_at).num_minutes(), 445, "23:20 the evening before to 06:45");
        assert_eq!(s.quality, Some(4));
    }

    // Older entries on request.
    click(&mut h, "Show earlier");
    wait(&mut h, "the earlier entries", |st| st.ui.health.is_loaded());
    settle(&mut h);
    assert!(h.query_by_label("Showing the last 120 days.").is_some());
    shot(&mut h, "h15-show-earlier");

    // A meal of foods: search, add, a new food, live totals.
    click(&mut h, "Diet");
    click(&mut h, "Log meal");
    type_text(&mut h, "가슴살");
    shot(&mut h, "h16-meal-search");
    click(&mut h, "마일드 가슴살");
    type_text(&mut h, "신라면");
    click(&mut h, "신라면 건면");
    type_text(&mut h, "Greek yogurt");
    click(&mut h, "New food \u{201c}Greek yogurt\u{201d}");
    fill(&mut h, "Serving size (g)", "150");
    fill(&mut h, "Energy (kcal)", "97");
    fill(&mut h, "Protein (g)", "9");
    fill(&mut h, "Carbs (g)", "3.6");
    fill(&mut h, "Fat (g)", "5");
    shot(&mut h, "h17-new-food");
    click(&mut h, "Save food");
    wait(&mut h, "the new food", |st| st.ui.health.foods().iter().any(|f| f.name == "Greek yogurt"));
    shot(&mut h, "h18-meal-foods");
    click(&mut h, "Lunch");
    click(&mut h, "Log");
    wait(&mut h, "the meal to save", |st| !st.ui.health.dialog_open());
    {
        let st = &h.state().state;
        let me = own_id(st);
        let meal = st
            .ui
            .health
            .entries()
            .iter()
            .filter(|e| e.user_id == me && e.date == today)
            .find_map(|e| match &e.data {
                HealthData::Meal(m) if m.items.len() == 3 => Some(m.clone()),
                _ => None,
            })
            .expect("the meal of three foods");
        assert_eq!(meal.description, "마일드 가슴살, 신라면 건면, Greek yogurt");
        assert_eq!(meal.calories, Some(595), "totals come from the foods (110.4 + 339.5 + 145.5)");
        assert_eq!(meal.meal, MealType::Lunch);
    }
    shot(&mut h, "h19-diet-after-log");

    // Edit one's own entry.
    let entry = {
        let st = &h.state().state;
        let me = own_id(st);
        st.ui.health.entries().iter().find(|e| e.user_id == me && e.data.kind() == HealthKind::Meal && e.note.contains("team")).cloned().expect("a noted dinner")
    };
    health::open_edit(&mut h.state_mut().state, &entry);
    h.run_steps(4);
    shot(&mut h, "h20-edit-meal");
    click(&mut h, "Cancel");

    // The food database: browse, edit, and delete after confirming.
    click(&mut h, "Foods");
    shot(&mut h, "h21-foods");
    click(&mut h, "마일드 가슴살");
    shot(&mut h, "h22-edit-food");
    click(&mut h, "Cancel");
    click(&mut h, "Greek yogurt");
    fill(&mut h, "Serving size (g)", "170");
    click(&mut h, "Save food");
    wait(&mut h, "the edited food", |st| st.ui.health.foods().iter().any(|f| f.name == "Greek yogurt" && f.serving_amount == 170.0));
    h.get_by_label("Silken tofu").scroll_to_me();
    h.run_steps(4);
    let row = h.get_by_label("Silken tofu").rect();
    h.hover_at(row.center());
    h.run_steps(3);
    click(&mut h, "Delete Silken tofu");
    shot(&mut h, "h23-delete-food");
    click(&mut h, "Delete");
    wait(&mut h, "the deleted food", |st| !st.ui.health.foods().iter().any(|f| f.name == "Silken tofu"));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!h.state().state.ui.health.dialog_open());

    // Hovering one's own entry offers edit and delete; a delete can be undone.
    let before = h.state().state.ui.health.entries().len();
    let snack = "Snack · Banana · 105 kcal · 1 g protein";
    h.get_all_by_label(snack).next().expect("a snack row").scroll_to_me();
    h.run_steps(6);
    let row = h.get_all_by_label(snack).next().expect("a snack row").rect();
    h.hover_at(row.center());
    h.run_steps(3);
    shot(&mut h, "h24-row-hover");
    click(&mut h, "Delete");
    wait(&mut h, "the delete", |st| st.toasts.iter().any(|t| t.text == "Entry deleted" && t.action.is_some()));
    assert_eq!(h.state().state.ui.health.entries().len(), before - 1);
    shot(&mut h, "h25-undo-toast");
    click(&mut h, "Undo");
    wait(&mut h, "the undo", |st| st.ui.health.entries().len() == before);
    assert!(h.state().state.ui.health.entries().iter().any(|e| e.date == today - Days::new(1) && matches!(&e.data, HealthData::Meal(m) if m.description == "Banana")));
    h.hover_at(egui::pos2(5.0, 5.0));
    h.state_mut().state.toasts.clear();

    // Dark.
    set_theme(&mut h, true);
    set_tab(&mut h, Tab::Overview);
    shot(&mut h, "h26-dark-overview");
    set_tab(&mut h, Tab::Diet);
    shot(&mut h, "h27-dark-diet");
    click(&mut h, "Log meal");
    type_text(&mut h, "순두부");
    click(&mut h, "순두부");
    shot(&mut h, "h28-dark-meal");
    click(&mut h, "Cancel");
    click(&mut h, "Foods");
    shot(&mut h, "h29-dark-foods");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    set_theme(&mut h, false);

    // A narrow window.
    h.set_size(egui::vec2(800.0, 700.0));
    set_tab(&mut h, Tab::Overview);
    shot(&mut h, "h30-narrow-overview");
    set_tab(&mut h, Tab::Workouts);
    shot(&mut h, "h31-narrow-workouts");
    click(&mut h, "Log workout");
    click(&mut h, "Walk");
    shot(&mut h, "h32-narrow-log-workout");
    click(&mut h, "Cancel");
    h.state_mut().state.prefs.sidebar_open = false;
    set_tab(&mut h, Tab::Overview);
    shot(&mut h, "h33-narrow-no-sidebar");
    h.state_mut().state.prefs.sidebar_open = true;
    h.set_size(egui::vec2(1280.0, 820.0));

    // A viewer sees everything but can't log.
    {
        let st = &mut h.state_mut().state;
        st.net.api.set_token(Some(viewer_token));
        let me: Me = st.net.rt.block_on(st.net.api.get("/api/me")).expect("viewer");
        st.signed_in(me);
        st.switch_workspace(ws);
    }
    wait(&mut h, "the viewer's workspace", |st| st.workspace == Some(ws) && st.tree_loaded && st.role() == Some(WsRole::Viewer));
    h.state_mut().state.navigate(Route::Health);
    wait(&mut h, "the viewer's health log", |st| st.ui.health.is_loaded());
    settle(&mut h);
    assert!(h.query_by_role_and_label(Role::Button, "Log").is_none(), "viewers can't log");
    shot(&mut h, "h34-viewer");
    click(&mut h, "Foods");
    assert!(h.query_by_role_and_label(Role::Button, "New food").is_none(), "viewers only browse foods");
    shot(&mut h, "h35-viewer-foods");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);

    // A workspace with nothing logged yet.
    let own = h.state().state.workspaces.iter().find(|w| w.role == WsRole::Owner).map(|w| w.id).expect("the viewer's own workspace");
    h.state_mut().state.switch_workspace(own);
    wait(&mut h, "the empty workspace", |st| st.workspace == Some(own) && st.tree_loaded);
    h.state_mut().state.navigate(Route::Health);
    wait(&mut h, "the empty health log", |st| st.ui.health.is_loaded());
    settle(&mut h);
    assert!(h.state().state.ui.health.entries().is_empty());
    shot(&mut h, "h36-empty-overview");
    set_tab(&mut h, Tab::Workouts);
    shot(&mut h, "h37-empty-workouts");

    h.state_mut().state.shutdown();
}
