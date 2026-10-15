//! Accounts and sessions.
//!
//! Users sign up with an email and password (argon2id). A session is a random bearer
//! token; only its SHA-256 is stored, so a leaked database doesn't leak sessions.

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::extract::{FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};
use axum::{Json, Router, routing};
use base64::Engine as _;
use note_core::api::{AuthResponse, ChangePassword, Id, LoginRequest, Me, ServerInfo, SignupRequest, Topic, UpdateProfile, User};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use crate::AppState;
use crate::db::{self, id_str, optional};
use crate::error::{ApiResult, AppError};
use crate::workspaces;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/info", routing::get(info))
        .route("/api/auth/signup", routing::post(signup))
        .route("/api/auth/login", routing::post(login))
        .route("/api/auth/logout", routing::post(logout))
        .route("/api/me", routing::get(me).patch(update_profile))
        .route("/api/me/password", routing::post(change_password))
}

/// The signed-in caller.
#[derive(Clone, Debug)]
pub struct AuthUser {
    pub id: Id,
    pub email: String,
    pub name: String,
}

impl AuthUser {
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() { self.email.split('@').next().unwrap_or(&self.email).to_owned() } else { self.name.clone() }
    }
}

pub fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ")?.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

pub fn token_hash(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}

/// Looks up a session token.
pub fn user_for_token(conn: &Connection, token: &str) -> ApiResult<Option<AuthUser>> {
    optional(conn.query_row(
        "SELECT u.id, u.email, u.name FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token_hash = ?",
        [token_hash(token)],
        |r| Ok(AuthUser { id: db::get_id(r, "id")?, email: r.get("email")?, name: r.get("name")? }),
    ))
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let token = bearer(&parts.headers).ok_or_else(AppError::unauthorized)?;
        state.db.run(move |c| user_for_token(c, &token)).await?.ok_or_else(AppError::unauthorized)
    }
}

/// Lowercases and checks an email address.
pub fn normalize_email(raw: &str) -> ApiResult<String> {
    let email = raw.trim().to_lowercase();
    let valid = email.len() <= 320
        && email.split_once('@').is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty() && !domain.starts_with('.'))
        && !email.chars().any(char::is_whitespace);
    if !valid {
        return Err(AppError::bad_request("Enter a valid email address"));
    }
    Ok(email)
}

fn check_password(password: &str) -> ApiResult<()> {
    if password.chars().count() < 8 {
        return Err(AppError::bad_request("Use at least 8 characters for the password"));
    }
    if password.len() > 1024 {
        return Err(AppError::bad_request("That password is too long"));
    }
    Ok(())
}

pub fn hash_password(password: &str) -> ApiResult<String> {
    let salt = SaltString::encode_b64(&rand::random::<[u8; 16]>()).map_err(AppError::internal)?;
    Argon2::default().hash_password(password.as_bytes(), &salt).map(|h| h.to_string()).map_err(AppError::internal)
}

fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// A real hash to verify against for unknown emails, so they take as long as known ones.
fn dummy_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| hash_password("not a real password").unwrap_or_default())
}

fn new_token() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

pub(crate) fn create_session(conn: &Connection, user: Id) -> ApiResult<String> {
    let token = new_token();
    let now = db::now_ts();
    conn.execute(
        "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at) VALUES (?, ?, ?, ?)",
        params![token_hash(&token), id_str(user), now, now],
    )?;
    Ok(token)
}

pub fn load_user(conn: &Connection, id: Id) -> ApiResult<User> {
    optional(conn.query_row("SELECT id, email, name, avatar FROM users WHERE id = ?", [id_str(id)], user_from_row))?
        .ok_or_else(|| AppError::not_found("User not found"))
}

pub fn user_from_row(r: &rusqlite::Row) -> rusqlite::Result<User> {
    Ok(User { id: db::get_id(r, "id")?, email: r.get("email")?, name: r.get("name")?, avatar: db::get_opt_id(r, "avatar")? })
}

/// Whether `email` may create an account here. The very first account always may, so a
/// fresh server can be set up; after that a non-empty allowlist decides, else `open_signup`.
pub fn signup_allowed(conn: &Connection, email: &str, open_signup: bool) -> ApiResult<bool> {
    let users: i64 = conn.query_row("SELECT count(*) FROM users", [], |r| r.get(0))?;
    if users == 0 {
        return Ok(true);
    }
    let listed: i64 = conn.query_row("SELECT count(*) FROM signup_allowlist", [], |r| r.get(0))?;
    if listed > 0 {
        let ok: i64 = conn.query_row("SELECT count(*) FROM signup_allowlist WHERE email = ?", [email], |r| r.get(0))?;
        return Ok(ok > 0);
    }
    Ok(open_signup)
}

async fn info(State(st): State<AppState>) -> ApiResult<Json<ServerInfo>> {
    let has_users = st.db.run(|c| Ok(c.query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0))? > 0)).await?;
    Ok(Json(ServerInfo {
        name: st.config.name.clone(),
        version: env!("CARGO_PKG_VERSION").into(),
        open_signup: st.config.open_signup,
        has_users,
    }))
}

#[derive(serde::Deserialize)]
struct SignupQuery {
    /// An invite link's token: it admits its holder where sign-up is closed.
    invite: Option<String>,
}

async fn signup(State(st): State<AppState>, Query(q): Query<SignupQuery>, Json(req): Json<SignupRequest>) -> ApiResult<Json<AuthResponse>> {
    let email = normalize_email(&req.email)?;
    check_password(&req.password)?;
    let name = req.name.trim().to_owned();
    if name.chars().count() > 100 {
        return Err(AppError::bad_request("That name is too long"));
    }
    let password = req.password.clone();
    let hash = tokio::task::spawn_blocking(move || hash_password(&password)).await??;
    let open = st.config.open_signup;
    let (token, user) = st
        .db
        .write(move |tx| {
            let exists: i64 = tx.query_row("SELECT count(*) FROM users WHERE email = ?", [&email], |r| r.get(0))?;
            if exists > 0 {
                return Err(AppError::conflict("An account with this email already exists. Sign in instead."));
            }
            let invited = q.invite.as_deref().is_some_and(|t| workspaces::invite_admits(tx, t, &email).unwrap_or(false));
            if !invited && !signup_allowed(tx, &email, open)? {
                return Err(AppError::forbidden("This email isn't allowed to sign up on this server."));
            }
            let id = Id::new_v4();
            tx.execute(
                "INSERT INTO users (id, email, name, password_hash, created_at) VALUES (?, ?, ?, ?, ?)",
                params![id_str(id), email, name, hash, db::now_ts()],
            )?;
            let display = if name.is_empty() { email.split('@').next().unwrap_or("My").to_owned() } else { name.clone() };
            workspaces::create_workspace(tx, id, &format!("{display}'s Workspace"), None, true)?;
            let token = create_session(tx, id)?;
            Ok((token, load_user(tx, id)?))
        })
        .await?;
    Ok(Json(AuthResponse { token, user }))
}

async fn login(State(st): State<AppState>, Json(req): Json<LoginRequest>) -> ApiResult<Json<AuthResponse>> {
    let email = req.email.trim().to_lowercase();
    let found: Option<(Id, String)> = st
        .db
        .run(move |c| optional(c.query_row("SELECT id, password_hash FROM users WHERE email = ?", [email], |r| Ok((db::get_id(r, "id")?, r.get(1)?)))))
        .await?;
    let password = req.password.clone();
    let user_id = tokio::task::spawn_blocking(move || match found {
        Some((id, hash)) if verify_password(&password, &hash) => Some(id),
        // Spend the same time on unknown emails so they can't be told apart by timing.
        _ => {
            let _ = verify_password(&password, dummy_hash());
            None
        }
    })
    .await?
    .ok_or_else(|| AppError::unauthorized_with("That email and password don't match an account"))?;
    let (token, user) = st.db.write(move |tx| Ok((create_session(tx, user_id)?, load_user(tx, user_id)?))).await?;
    Ok(Json(AuthResponse { token, user }))
}

async fn logout(State(st): State<AppState>, headers: HeaderMap) -> ApiResult<Json<()>> {
    if let Some(token) = bearer(&headers) {
        let session = token_hash(&token);
        let s = session.clone();
        st.db.write(move |tx| Ok(tx.execute("DELETE FROM sessions WHERE token_hash = ?", [s])?)).await?;
        // Its live connections end with it.
        st.hub.drop_session(&session);
    }
    Ok(Json(()))
}

async fn me(State(st): State<AppState>, user: AuthUser) -> ApiResult<Json<Me>> {
    let me = st
        .db
        .run(move |c| Ok(Me { user: load_user(c, user.id)?, workspaces: workspaces::list_for_user(c, user.id)? }))
        .await?;
    Ok(Json(me))
}

async fn update_profile(State(st): State<AppState>, user: AuthUser, Json(req): Json<UpdateProfile>) -> ApiResult<Json<User>> {
    if let Some(name) = &req.name
        && name.trim().chars().count() > 100
    {
        return Err(AppError::bad_request("That name is too long"));
    }
    let (updated, files) = st
        .db
        .write(move |tx| {
            if let Some(name) = &req.name {
                tx.execute("UPDATE users SET name = ? WHERE id = ?", params![name.trim(), id_str(user.id)])?;
            }
            let mut files = Vec::new();
            if let Some(avatar) = req.avatar {
                if let Some(asset) = avatar {
                    let owned: i64 = tx.query_row(
                        "SELECT count(*) FROM assets WHERE id = ? AND uploaded_by = ? AND page_id IS NULL",
                        params![id_str(asset), id_str(user.id)],
                        |r| r.get(0),
                    )?;
                    if owned == 0 {
                        return Err(AppError::bad_request("Upload the picture first"));
                    }
                }
                let old: Option<String> = tx.query_row("SELECT avatar FROM users WHERE id = ?", [id_str(user.id)], |r| r.get(0))?;
                tx.execute("UPDATE users SET avatar = ? WHERE id = ?", params![avatar.map(id_str), id_str(user.id)])?;
                // A removed or replaced picture's file goes (as when uploading a new one).
                if let Some(old) = old.filter(|old| Some(old.as_str()) != avatar.map(id_str).as_deref()) {
                    if let Some(path) = optional(tx.query_row("SELECT path FROM assets WHERE id = ? AND page_id IS NULL", [&old], |r| r.get::<_, String>(0)))? {
                        files.push(path);
                    }
                    tx.execute("DELETE FROM assets WHERE id = ? AND page_id IS NULL", [&old])?;
                }
            }
            Ok((load_user(tx, user.id)?, files))
        })
        .await?;
    crate::assets::remove_files(&st, files).await;
    // People who can see this user's name (workspace co-members) refresh member lists.
    let peers = st.db.run(move |c| workspaces::peers_of(c, user.id)).await?;
    st.hub.notify(peers.iter().copied().chain([user.id]), Topic::Profile);
    Ok(Json(updated))
}

async fn change_password(State(st): State<AppState>, headers: HeaderMap, user: AuthUser, Json(req): Json<ChangePassword>) -> ApiResult<Json<()>> {
    check_password(&req.new)?;
    let hash: String = st
        .db
        .run(move |c| Ok(c.query_row("SELECT password_hash FROM users WHERE id = ?", [id_str(user.id)], |r| r.get(0))?))
        .await?;
    let (current, new) = (req.current.clone(), req.new.clone());
    let new_hash = tokio::task::spawn_blocking(move || {
        if !verify_password(&current, &hash) {
            return Err(AppError::bad_request("The current password is wrong"));
        }
        hash_password(&new)
    })
    .await??;
    let keep = bearer(&headers).map(|t| token_hash(&t)).unwrap_or_default();
    let k = keep.clone();
    st.db
        .write(move |tx| {
            tx.execute("UPDATE users SET password_hash = ? WHERE id = ?", params![new_hash, id_str(user.id)])?;
            // Sign out every other device.
            tx.execute("DELETE FROM sessions WHERE user_id = ? AND token_hash <> ?", params![id_str(user.id), k])?;
            Ok(())
        })
        .await?;
    st.hub.drop_other_sessions(user.id, &keep);
    Ok(Json(()))
}

impl AppError {
    pub fn unauthorized_with(message: impl Into<String>) -> Self {
        AppError::new(axum::http::StatusCode::UNAUTHORIZED, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails() {
        assert_eq!(normalize_email("  Me@Example.COM ").unwrap(), "me@example.com");
        assert!(normalize_email("nope").is_err());
        assert!(normalize_email("@x.com").is_err());
        assert!(normalize_email("a b@x.com").is_err());
    }

    #[test]
    fn passwords() {
        let h = hash_password("correct horse").unwrap();
        assert!(verify_password("correct horse", &h));
        assert!(!verify_password("wrong", &h));
        assert!(!verify_password("x", "not a hash"));
    }
}
