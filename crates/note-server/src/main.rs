//! `note-server` command line: run the server, or manage the sign-up allowlist and
//! passwords on its data directory.
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

use std::path::PathBuf;

use anyhow::{Context, bail};
use note_server::{Config, auth, db};
use rusqlite::params;

const USAGE: &str = "Usage:
  note-server [serve] [--bind ADDR] [--data DIR] [--closed-signup] [--name NAME]
  note-server allow add|remove EMAIL [--data DIR]
  note-server allow list [--data DIR]
  note-server reset-password EMAIL NEW_PASSWORD [--data DIR]

Environment: NOTES_BIND, NOTES_DATA, NOTES_CLOSED_SIGNUP=1, NOTES_NAME, RUST_LOG.
Defaults: --bind 127.0.0.1:7878 --data ./data";

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "note_server=info,tower_http=warn".into()))
        .init();

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        args.remove(i);
        (i < args.len()).then(|| args.remove(i))
    };
    let mut config = Config::new(take("--data").or_else(|| std::env::var("NOTES_DATA").ok()).unwrap_or_else(|| "data".into()));
    if let Some(bind) = take("--bind").or_else(|| std::env::var("NOTES_BIND").ok()) {
        config.bind = bind.parse().context("--bind must look like 127.0.0.1:7878")?;
    }
    if let Some(name) = take("--name").or_else(|| std::env::var("NOTES_NAME").ok()) {
        config.name = name;
    }
    if let Some(i) = args.iter().position(|a| a == "--closed-signup") {
        args.remove(i);
        config.open_signup = false;
    }
    if std::env::var("NOTES_CLOSED_SIGNUP").is_ok_and(|v| v == "1" || v == "true") {
        config.open_signup = false;
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return Ok(());
    }

    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["serve"] => serve(config),
        ["allow", "add", email] => {
            let email = auth::normalize_email(email).map_err(|e| anyhow::anyhow!(e.message))?;
            let conn = open(&config.data_dir)?;
            conn.execute("INSERT OR IGNORE INTO signup_allowlist (email, created_at) VALUES (?, ?)", params![email, db::now_ts()])?;
            println!("{email} may sign up");
            Ok(())
        }
        ["allow", "remove", email] => {
            let conn = open(&config.data_dir)?;
            conn.execute("DELETE FROM signup_allowlist WHERE email = ?", [email.trim().to_lowercase()])?;
            println!("removed {email}");
            Ok(())
        }
        ["allow", "list"] => {
            let conn = open(&config.data_dir)?;
            let mut stmt = conn.prepare("SELECT email FROM signup_allowlist ORDER BY email")?;
            let emails: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            if emails.is_empty() {
                println!("The allowlist is empty: {}", if config.open_signup { "anyone may sign up" } else { "only the first account may sign up" });
            }
            for e in emails {
                println!("{e}");
            }
            Ok(())
        }
        ["reset-password", email, password] => {
            if password.chars().count() < 8 {
                bail!("use at least 8 characters");
            }
            let conn = open(&config.data_dir)?;
            let hash = auth::hash_password(password).map_err(|e| anyhow::anyhow!(e.message))?;
            let n = conn.execute("UPDATE users SET password_hash = ? WHERE email = ?", params![hash, email.trim().to_lowercase()])?;
            if n == 0 {
                bail!("no account for {email}");
            }
            conn.execute("DELETE FROM sessions WHERE user_id = (SELECT id FROM users WHERE email = ?)", [email.trim().to_lowercase()])?;
            println!("password changed; {email} was signed out everywhere");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

fn open(data: &PathBuf) -> anyhow::Result<r2d2::PooledConnection<r2d2_sqlite::SqliteConnectionManager>> {
    std::fs::create_dir_all(data)?;
    let db = db::Db::open(&data.join("notes.sqlite3"))?;
    db.conn().map_err(|e| anyhow::anyhow!(e.message))
}

fn serve(config: Config) -> anyhow::Result<()> {
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async move {
        let running = note_server::start(config).await?;
        println!("Notes server on http://{}", running.addr);
        tokio::signal::ctrl_c().await?;
        println!("Saving and stopping…");
        running.stop().await;
        Ok(())
    })
}
