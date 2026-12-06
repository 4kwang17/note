//! Accounts and sessions: sign-up (and who may), login, logout, password changes, the
//! profile and profile pictures, and what a new account starts with.

mod common;

use common::*;
use note_core::api::{
    ApiError, AuthResponse, ChangePassword, CreateInvite, Food, Invite, LoginRequest, Me, Member, PageTree, Role, ServerInfo, SignupRequest,
    Topic, UpdateProfile, User as ApiUser, Workspace,
};

fn signup_req(email: &str, password: &str, name: &str) -> SignupRequest {
    SignupRequest { email: email.into(), password: password.into(), name: name.into() }
}

#[tokio::test(flavor = "multi_thread")]
async fn signup_normalises_the_email_and_makes_a_personal_workspace() {
    let server = Server::start().await;
    let res: AuthResponse =
        server.api().post("/api/auth/signup", &signup_req("  Ada.Lovelace@Example.COM ", PASSWORD, " Ada Lovelace ")).await.unwrap();
    assert_eq!(res.user.email, "ada.lovelace@example.com");
    assert_eq!(res.user.name, "Ada Lovelace");
    assert_eq!(res.user.avatar, None);

    let api = server.api().with_token(&res.token);
    let me: Me = api.get("/api/me").await.unwrap();
    assert_eq!(me.user, res.user);
    assert_eq!(me.workspaces.len(), 1);
    assert_eq!(me.workspaces[0].name, "Ada Lovelace's Workspace");
    assert_eq!(me.workspaces[0].role, Role::Owner);
    let members: Vec<Member> = api.get(&format!("/api/workspaces/{}/members", me.workspaces[0].id)).await.unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!((members[0].user.id, members[0].role), (res.user.id, Role::Owner));

    // Signing in works with the address in any case.
    let again: AuthResponse =
        server.api().post("/api/auth/login", &LoginRequest { email: "ADA.lovelace@example.com ".into(), password: PASSWORD.into() }).await.unwrap();
    assert_eq!(again.user.id, res.user.id);
    assert_ne!(again.token, res.token);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_account_starts_with_a_getting_started_page_and_the_default_foods() {
    let server = Server::start().await;
    let ann = server.signup_named("ann@example.com", "Ann").await;

    let tree: PageTree = ann.tree(ann.ws).await;
    assert_eq!(tree.pages.len(), 1, "{:?}", tree.pages);
    let welcome = &tree.pages[0];
    assert_eq!(welcome.title, "Getting started");
    assert_eq!(welcome.icon.as_deref(), Some("👋"));
    assert_eq!(welcome.parent_id, None);
    assert_eq!(welcome.created_by, Some(ann.id()));
    assert_eq!(welcome.access, note_core::api::Access::Full);
    assert!(welcome.is_live());
    assert!(tree.shares.is_empty() && tree.favorites.is_empty());
    // Its body text is searchable without anyone opening the page first.
    assert_eq!(ann.search_ids(ann.ws, "keyboard shortcuts").await, vec![welcome.id]);

    // The page has a body to read.
    let body = server.body(&ann, welcome.id).await;
    let texts = body.texts();
    assert!(texts.iter().any(|t| t.starts_with("Welcome to Notes")), "{texts:?}");
    assert!(texts.contains(&"Writing".to_owned()), "{texts:?}");
    assert!(body.kinds().contains(&note_core::doc::BlockType::Todo));

    let foods: Vec<Food> = ann.api.get(&format!("/api/workspaces/{}/foods", ann.ws)).await.unwrap();
    assert_eq!(foods.len(), 11);
    let chicken = foods.iter().find(|f| f.name == "마일드 가슴살").expect("default chicken");
    assert_eq!(chicken.brand, "홀리닭");
    assert_eq!(chicken.unit, note_core::api::FoodUnit::G);
    assert_eq!(chicken.serving_amount, 110.0);
    assert_eq!(chicken.nutrients.kcal, 100.4);
    assert!(foods.iter().all(|f| f.created_by.is_none() && f.workspace_id == ann.ws));

    // Workspaces made later get the foods but no pages.
    let team = ann.workspace("Team").await;
    assert!(ann.tree(team).await.pages.is_empty());
    let team_foods: Vec<Food> = ann.api.get(&format!("/api/workspaces/{team}/foods")).await.unwrap();
    assert_eq!(team_foods.len(), 11);
}

#[tokio::test(flavor = "multi_thread")]
async fn signup_refuses_bad_and_duplicate_accounts() {
    let server = Server::start().await;
    let api = server.api();
    for (email, password, name) in [
        ("dave@example.com", "short", ""),
        ("dave@example.com", "1234567", ""),
        ("not-an-email", PASSWORD, ""),
        ("@example.com", PASSWORD, ""),
        ("da ve@example.com", PASSWORD, ""),
        ("dave@", PASSWORD, ""),
        ("dave@example.com", PASSWORD, &"x".repeat(101)),
    ] {
        expect_status(api.post::<AuthResponse>("/api/auth/signup", &signup_req(email, password, name)).await, StatusCode::BAD_REQUEST);
    }
    // Nothing was created.
    let info: ServerInfo = api.get("/api/info").await.unwrap();
    assert!(!info.has_users);
    // Eight characters is enough.
    let ok: AuthResponse = api.post("/api/auth/signup", &signup_req("dave@example.com", "12345678", "")).await.unwrap();
    assert_eq!(ok.user.email, "dave@example.com");
    assert!(api.get::<ServerInfo>("/api/info").await.unwrap().has_users);

    // The same address again is refused, whatever its case.
    let message = expect_status(api.post::<AuthResponse>("/api/auth/signup", &signup_req(" DAVE@Example.com", PASSWORD, "")).await, StatusCode::CONFLICT);
    assert!(message.contains("already exists"), "{message}");
    // So are racing sign-ups: one account is made.
    let req = signup_req("twin@example.com", PASSWORD, "");
    let results = futures_util::future::join_all((0..4).map(|_| api.post::<AuthResponse>("/api/auth/signup", &req))).await;
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
    assert!(results.iter().filter_map(|r| r.as_ref().err()).all(|(status, _)| *status == StatusCode::CONFLICT));
    let users: i64 = server.sql_value("SELECT count(*) FROM users WHERE email = 'twin@example.com'", []);
    assert_eq!(users, 1);

    // A request that can't be read gets a JSON error too.
    let res = reqwest::Client::new()
        .post(format!("{}/api/auth/signup", server.base))
        .header("content-type", "application/json")
        .body(r#"{"email": "x@example.com"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let text = res.text().await.unwrap();
    let body: ApiError = serde_json::from_str(&text).unwrap_or_else(|_| panic!("not a JSON error: {text}"));
    assert!(body.error.contains("password"), "{}", body.error);
}

#[tokio::test(flavor = "multi_thread")]
async fn login_needs_the_right_password_and_logout_ends_only_that_session() {
    let server = Server::start().await;
    let erin = server.signup("erin@example.com").await;
    let wrong = expect_status(server.login("erin@example.com", "wrong password").await, StatusCode::UNAUTHORIZED);
    let unknown = expect_status(server.login("nobody@example.com", PASSWORD).await, StatusCode::UNAUTHORIZED);
    // Unknown emails can't be told apart from wrong passwords.
    assert_eq!(wrong, unknown);
    let again = server.login("erin@example.com", PASSWORD).await.unwrap();
    assert_eq!(again.id(), erin.id());
    assert_ne!(again.token, erin.token);

    // Requests need a valid session.
    expect_status(server.api().get::<Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    expect_status(server.api().with_token("not-a-session").get::<Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    expect_status(server.api().with_token("").get::<Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    expect_status(server.api().get::<PageTree>(&format!("/api/workspaces/{}/pages", erin.ws)).await, StatusCode::UNAUTHORIZED);

    // Logging out ends that session, not the other one.
    let _: () = erin.api.post("/api/auth/logout", &()).await.unwrap();
    expect_status(erin.api.get::<Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    let me: Me = again.api.get("/api/me").await.unwrap();
    assert_eq!(me.user.id, erin.id());
    // Logging out without (or with a stale) session is harmless.
    let _: () = server.api().post("/api/auth/logout", &()).await.unwrap();
    let _: () = erin.api.post("/api/auth/logout", &()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_the_password_signs_out_the_other_sessions_and_their_live_channels() {
    let server = Server::start().await;
    let here = server.signup("ivy@example.com").await;
    let elsewhere = server.login("ivy@example.com", PASSWORD).await.unwrap();
    let page = here.page("Diary").await;

    let wrong = here.api.post::<()>("/api/me/password", &ChangePassword { current: "not it at all".into(), new: "a new password".into() }).await;
    expect_status(wrong, StatusCode::BAD_REQUEST);
    let short = here.api.post::<()>("/api/me/password", &ChangePassword { current: PASSWORD.into(), new: "short".into() }).await;
    expect_status(short, StatusCode::BAD_REQUEST);
    // Failed attempts change nothing.
    let _: Me = elsewhere.api.get("/api/me").await.unwrap();

    // The other device has the page open when the password changes.
    let mut other = server.live(&elsewhere).await;
    other.open(page).await.unwrap();
    let mut mine = server.live(&here).await;
    let _: () = here.api.post("/api/me/password", &ChangePassword { current: PASSWORD.into(), new: "a new password".into() }).await.unwrap();
    let _: Me = here.api.get("/api/me").await.unwrap();
    expect_status(elsewhere.api.get::<Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    expect_status(server.login("ivy@example.com", PASSWORD).await, StatusCode::UNAUTHORIZED);

    // Its session is gone, so its open channel must not keep editing the page.
    assert!(other.closed_within(WAIT).await, "the signed-out session's live channel stays open");
    // A channel with the old token can't be opened again either.
    assert!(Live::try_connect(&server.base, Some(&elsewhere.token)).await.is_err());
    // This device's channel carries on.
    mine.send(&note_core::api::ClientMsg::Ping).await;
    mine.wait_for("pong", |m| matches!(m, note_core::api::ServerMsg::Pong).then_some(())).await;

    // Logging out closes that session's channel as well, and only that one.
    let third = server.login("ivy@example.com", "a new password").await.unwrap();
    let mut third_live = server.live(&third).await;
    let _: () = here.api.post("/api/auth/logout", &()).await.unwrap();
    assert!(mine.closed_within(WAIT).await, "the logged-out session's live channel stays open");
    assert!(!third_live.closed_within(QUIET).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn closed_signup_lets_in_the_first_account_the_allowlist_and_invites() {
    let server = Server::start_with(false).await;
    let info: ServerInfo = server.api().get("/api/info").await.unwrap();
    assert!(!info.open_signup && !info.has_users);
    // The allowlist (managed on the database file) names someone else, yet whoever sets the
    // server up can still create the first account (see `Config::open_signup`).
    server.sql("INSERT INTO signup_allowlist (email, created_at) VALUES ('friend@example.com', '2026-01-01T00:00:00.000Z')", []);
    let owner = server.signup("admin@example.com").await;
    let api = server.api();
    let signup = |token: Option<&str>, email: &str| {
        let path = match token {
            Some(t) => format!("/api/auth/signup?invite={}", encode(t)),
            None => "/api/auth/signup".to_owned(),
        };
        let api = api.clone();
        let req = signup_req(email, PASSWORD, "");
        async move { api.post::<AuthResponse>(&path, &req).await }
    };
    // After that the list decides, whatever the case of the email.
    let message = expect_status(signup(None, "guest@example.com").await, StatusCode::FORBIDDEN);
    assert!(message.contains("isn't allowed"), "{message}");
    server.signup(" Friend@Example.com").await;

    // An invite for someone else, or a made-up one, admits no one.
    let locked: Invite =
        owner.api.post(&format!("/api/workspaces/{}/invites", owner.ws), &CreateInvite { role: Role::Editor, email: Some("else@example.com".into()) }).await.unwrap();
    expect_status(signup(Some(&locked.token), "guest@example.com").await, StatusCode::FORBIDDEN);
    expect_status(signup(Some("made-up"), "guest@example.com").await, StatusCode::FORBIDDEN);
    // An open invite admits whoever holds it, until it's used.
    let invite: Invite = owner.api.post(&format!("/api/workspaces/{}/invites", owner.ws), &CreateInvite { role: Role::Editor, email: None }).await.unwrap();
    let guest = signup(Some(&invite.token), "guest@example.com").await.expect("the invite admits");
    let _: Workspace = api.with_token(&guest.token).post(&format!("/api/invites/{}/accept", invite.token), &()).await.unwrap();
    expect_status(signup(Some(&invite.token), "third@example.com").await, StatusCode::FORBIDDEN);
    // The email-locked one admits its own address.
    signup(Some(&locked.token), "else@example.com").await.expect("the locked invite admits its email");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_allowlist_limits_sign_up_once_it_has_entries() {
    let server = Server::start().await;
    // The first account: anyone, the list being empty.
    server.signup("first@example.com").await;
    server.sql("INSERT INTO signup_allowlist (email, created_at) VALUES ('listed@example.com', '2026-01-01T00:00:00.000Z')", []);

    let stranger = server.api().post::<AuthResponse>("/api/auth/signup", &signup_req("stranger@example.com", PASSWORD, "")).await;
    expect_status(stranger, StatusCode::FORBIDDEN);
    // Listed emails match whatever their case.
    server.signup("LISTED@example.com").await;
    // Signing in is unaffected.
    server.login("first@example.com", PASSWORD).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_profile_name_and_picture_can_change() {
    let server = Server::start().await;
    let kim = server.signup("kim@example.com").await;
    let peer = server.signup("peer@example.com").await;
    let other = server.signup("other@example.com").await;
    server.add_member(&kim, kim.ws, &peer, Role::Editor).await;
    let mut peer_live = server.live(&peer).await;

    let updated: ApiUser = kim.api.patch("/api/me", &UpdateProfile { name: Some("  Kim Lee ".into()), avatar: None }).await.unwrap();
    assert_eq!(updated.name, "Kim Lee");
    let me: Me = kim.api.get("/api/me").await.unwrap();
    assert_eq!(me.user.name, "Kim Lee");
    // Co-members refresh their member lists.
    peer_live.invalidated(Topic::Profile).await;
    let members: Vec<Member> = peer.api.get(&format!("/api/workspaces/{}/members", kim.ws)).await.unwrap();
    assert!(members.iter().any(|m| m.user.name == "Kim Lee"));
    let long = kim.api.patch::<ApiUser>("/api/me", &UpdateProfile { name: Some("x".repeat(101)), avatar: None }).await;
    expect_status(long, StatusCode::BAD_REQUEST);

    // A picture.
    let user: ApiUser = kim.api.upload("/api/me/avatar", "me.png", "image/png", PNG.to_vec()).await.unwrap();
    let first = user.avatar.expect("an avatar");
    let me: Me = kim.api.get("/api/me").await.unwrap();
    assert_eq!(me.user.avatar, Some(first));

    // Anyone signed in can load it; it's an image.
    let file = other.api.download(&format!("/api/assets/{first}")).await.unwrap();
    assert_eq!(file.bytes, PNG);
    assert_eq!(file.content_type, "image/png");
    expect_status(server.api().download(&format!("/api/assets/{first}")).await, StatusCode::UNAUTHORIZED);

    // Pictures only.
    for (name, mime, data) in [
        ("me.svg", "image/svg+xml", b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec()),
        ("me.txt", "text/plain", b"hello".to_vec()),
        ("me.png", "image/png", b"not really a png".to_vec()),
    ] {
        expect_status(kim.api.upload::<ApiUser>("/api/me/avatar", name, mime, data).await, StatusCode::BAD_REQUEST);
    }

    // A new picture replaces the old one, whose file goes.
    let user: ApiUser = kim.api.upload("/api/me/avatar", "me2.png", "image/png", PNG.to_vec()).await.unwrap();
    let second = user.avatar.unwrap();
    assert_ne!(first, second);
    expect_status(kim.api.download(&format!("/api/assets/{first}")).await, StatusCode::NOT_FOUND);

    // Someone else's picture (or a page's file) can't be made yours.
    let theirs: ApiUser = other.api.upload("/api/me/avatar", "o.png", "image/png", PNG.to_vec()).await.unwrap();
    let steal = kim.api.patch::<ApiUser>("/api/me", &UpdateProfile { name: None, avatar: Some(theirs.avatar) }).await;
    expect_status(steal, StatusCode::BAD_REQUEST);
    let page = kim.page("Pics").await;
    let page_file = kim.upload(page, "p.png", "image/png", PNG).await.unwrap();
    let attached = kim.api.patch::<ApiUser>("/api/me", &UpdateProfile { name: None, avatar: Some(Some(page_file.id)) }).await;
    expect_status(attached, StatusCode::BAD_REQUEST);

    // Removing the picture clears it, and its file goes too.
    let user: ApiUser = kim.api.patch("/api/me", &UpdateProfile { name: None, avatar: Some(None) }).await.unwrap();
    assert_eq!(user.avatar, None);
    expect_status(other.api.download(&format!("/api/assets/{second}")).await, StatusCode::NOT_FOUND);
    let files = std::fs::read_dir(server.path(&format!("assets/users/{}", kim.id()))).unwrap().count();
    assert_eq!(files, 0, "the removed picture's file is still stored");
}
