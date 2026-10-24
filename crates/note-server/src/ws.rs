//! `/api/ws`: the app's live channel (page body sync, presence, change notices).

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::{Router, routing};
use futures_util::{SinkExt, StreamExt};
use note_core::api::{ClientMsg, ServerMsg};
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::AppState;
use crate::auth::{AuthUser, bearer, token_hash, user_for_token};
use crate::error::{ApiResult, AppError};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/ws", routing::get(upgrade))
}

#[derive(Deserialize)]
struct WsQuery {
    token: Option<String>,
}

async fn upgrade(State(st): State<AppState>, headers: HeaderMap, Query(q): Query<WsQuery>, ws: WebSocketUpgrade) -> ApiResult<Response> {
    let token = bearer(&headers).or(q.token).ok_or_else(AppError::unauthorized)?;
    let session = token_hash(&token);
    let user = st.db.run(move |c| user_for_token(c, &token)).await?.ok_or_else(AppError::unauthorized)?;
    Ok(ws.max_message_size(48 * 1024 * 1024).on_upgrade(move |socket| serve(st, user, session, socket)))
}

async fn serve(st: AppState, user: AuthUser, session: String, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<ServerMsg>();
    let (incoming, messages) = mpsc::unbounded_channel::<ClientMsg>();

    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let Ok(text) = serde_json::to_string(&msg) else { continue };
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    let email = user.email.clone();
    let reader = tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            let text = match msg {
                Message::Text(t) => t,
                Message::Close(_) => break,
                _ => continue,
            };
            let Ok(msg) = serde_json::from_str::<ClientMsg>(&text) else {
                tracing::debug!("ignoring malformed message from {email}");
                continue;
            };
            if incoming.send(msg).is_err() {
                break;
            }
        }
    });

    channel(st, user, session, tx, messages).await;
    reader.abort();
    writer.abort();
}

/// The live channel of one connection: `messages` from the app in, answers out on `tx`. Ends
/// when the app stops sending or the session ends. The WebSocket runs it; so does an app
/// keeping the server inside itself ([`crate::embedded`]).
pub async fn channel(st: AppState, user: AuthUser, session: String, tx: mpsc::UnboundedSender<ServerMsg>, mut messages: mpsc::UnboundedReceiver<ClientMsg>) {
    let (conn, mut closed) = st.hub.connect(user.id, session, tx.clone());
    let _ = tx.send(ServerMsg::Hello { user: user.id, connection: conn });

    let name = user.display_name();
    loop {
        let msg = tokio::select! {
            msg = messages.recv() => match msg {
                Some(msg) => msg,
                None => break,
            },
            // The session ended (logout, or signed out by a password change).
            _ = &mut closed => break,
        };
        match msg {
            ClientMsg::Subscribe { page, sv } => {
                st.docs.subscribe(&st, conn, user.id, &user.email, &name, tx.clone(), page, &sv.0).await;
            }
            ClientMsg::Unsubscribe { page } => st.docs.unsubscribe(conn, page),
            ClientMsg::Update { page, update } => {
                if let Err(reason) = st.docs.update(conn, page, &update.0) {
                    tracing::debug!("rejected update for {page}: {reason}");
                    // An update racing a (re)subscription is dropped quietly: the client's
                    // state vector exchange on `Synced` resends whatever it was.
                    if reason == "read-only" {
                        let _ = tx.send(ServerMsg::Denied { page, reason: "You can't edit this page".into() });
                    }
                }
            }
            ClientMsg::Presence { page, cursor } => st.docs.presence(conn, page, cursor),
            ClientMsg::Ping => {
                let _ = tx.send(ServerMsg::Pong);
            }
        }
    }

    st.docs.disconnect(conn);
    st.hub.disconnect(conn);
}
