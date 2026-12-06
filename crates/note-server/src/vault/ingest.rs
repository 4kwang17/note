//! Reading the vault into the cache: pages from their files (exactly from their sidecars
//! while a file is unchanged), the calendar from `Calendar.md`, the health logs from
//! `Health/`, and the sidecars another device wrote.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use note_core::api::{CalendarEvent, EventColor, EventInput, HealthEntry, HealthKind, Id, Topic};
use note_core::doc::{Block, BlockDoc, BlockType, NewBlock, Placement, ROOT, extract};
use note_core::export::CALENDAR_FILE;
use note_core::import::{ImportFile, PlanOptions, data, plan_import};
use note_core::position::{key_between_lenient, name_order};
use note_core::vault::{self as layout, DataMeta, Merged, PageMeta, SavedBlock, TreePage, VaultMeta, hash, merge, restore_block};
use rusqlite::params;
use yrs::{ReadTxn, StateVector, Transact};

use super::files::{self, Seen};
use super::write::{Context, render_page};
use super::{PageRow, Synced, Vault, load_rows, save_json};
use crate::AppState;
use crate::db::{self, date_str, id_str};
use crate::error::{ApiResult, AppError};

/// The health log files, by the kind `data::parse_health` reads.
pub(super) const HEALTH_FILES: [(&str, &str); 3] = [("Sleep", "Health/Sleep.md"), ("Diet", "Health/Diet.md"), ("Workouts", "Health/Workouts.md")];

fn is_md(path: &str) -> bool {
    path.to_lowercase().ends_with(".md")
}

/// Files that are the workspace's data, not pages.
fn is_data(path: &str) -> bool {
    path == CALENDAR_FILE || path.starts_with(&format!("{}/", layout::HEALTH_DIR)) || path.starts_with(&format!("{}/", layout::ASSETS_DIR))
}

fn read(root: &Path, rel: &str) -> Option<Vec<u8>> {
    std::fs::read(files::abs(root, rel)).ok()
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(root: &Path, rel: &str) -> Option<T> {
    read(root, rel).and_then(|d| serde_json::from_slice(&d).ok())
}

fn notify(st: &AppState, vault: &Vault, topics: impl IntoIterator<Item = Topic>) {
    for t in topics {
        st.hub.notify([vault.user()], t);
    }
}

/// Reads what changed in the vault since it was last read (everything when `first`).
pub(super) async fn ingest(st: &AppState, vault: &Vault, s: &mut Synced, first: bool) -> anyhow::Result<()> {
    let root = vault.root.clone();
    let (now, metas) = tokio::task::spawn_blocking(move || -> std::io::Result<_> { Ok((files::walk(&root)?, files::walk_meta(&root)?)) }).await??;
    let changed = |path: &str, seen: &Seen| first || s.seen.get(path) != Some(seen);
    let gone = |path: &str| s.seen.contains_key(path) && !now.contains_key(path) && !metas.contains_key(path);
    let pages_changed = first || now.iter().any(|(p, seen)| is_md(p) && !is_data(p) && changed(p, seen)) || s.seen.keys().any(|p| is_md(p) && !is_data(p) && gone(p));
    // Sidecars another device wrote (ours are seen as we write them).
    let mut foreign: HashSet<Id> = HashSet::new();
    let prefix = format!("{}/pages/", layout::META_DIR);
    let sidecars: Vec<String> = metas.iter().filter(|(path, seen)| path.starts_with(&prefix) && changed(path, seen)).map(|(path, _)| path.clone()).collect();
    // On every core: a first reading takes every sidecar (71,000 took 5 s one by one).
    let root = vault.root.clone();
    let read: Vec<PageMeta> = tokio::task::spawn_blocking(move || {
        use rayon::prelude::*;
        sidecars.par_iter().filter_map(|path| read_json::<PageMeta>(&root, path)).collect()
    })
    .await?;
    for meta in read {
        if !first && s.pages.get(&meta.id) != Some(&meta) {
            foreign.insert(meta.id);
        }
        s.pages.insert(meta.id, meta);
    }
    let data_changed = |file: &str, meta: &str| {
        now.get(file).is_some_and(|seen| changed(file, seen)) || gone(file) || metas.get(meta).is_some_and(|seen| changed(meta, seen))
    };
    let calendar_changed = data_changed(CALENDAR_FILE, layout::CALENDAR_META);
    let health_changed = HEALTH_FILES.iter().any(|(_, f)| data_changed(f, layout::HEALTH_META));
    let foods_changed = metas.get(layout::FOODS_META).is_some_and(|seen| changed(layout::FOODS_META, seen));
    let meta_changed = metas.get(layout::VAULT_META).is_some_and(|seen| changed(layout::VAULT_META, seen));
    let seen_before = s.seen.clone();

    if pages_changed || !foreign.is_empty() {
        pages(st, vault, s, &now, &foreign, first).await?;
    }
    if calendar_changed {
        calendar(st, vault, s).await?;
    }
    if health_changed {
        health(st, vault, s).await?;
    }
    if foods_changed {
        foods(st, vault, s).await?;
    }
    if meta_changed {
        workspace_meta(st, vault, s).await?;
    }
    // Remember the files as they are now; what was read is in step with the cache. Files
    // written above (sidecars) are newer than the walk: read as changed, they would be read
    // and written again, and again.
    let written: Vec<(String, Seen)> = s.seen.iter().filter(|(path, seen)| seen_before.get(*path) != Some(*seen)).map(|(path, seen)| (path.clone(), seen.clone())).collect();
    s.seen = now.into_iter().chain(metas).chain(written).collect();
    Ok(())
}

/// The base path of a planned page (see `TreePage::base`) and whether its file is inside
/// its folder.
fn base_of(path: &str) -> (String, bool) {
    if is_md(path) { layout::base_of_file(path) } else { (path.trim_end_matches('/').to_owned(), false) }
}

/// A new page's body: its document state, search text and linked pages.
type NewBody = (Vec<u8>, String, Vec<String>);

/// A page's blocks in a fresh document, for inserting it.
fn body_state(blocks: &[NewBlock]) -> NewBody {
    let doc = yrs::Doc::new();
    let bd = BlockDoc::new(&doc);
    {
        let mut txn = doc.transact_mut();
        if blocks.is_empty() {
            bd.insert(&mut txn, &NewBlock::new(BlockType::Paragraph), &Placement::End(ROOT.into()));
        } else {
            bd.insert_many(&mut txn, blocks, &Placement::End(ROOT.into()));
        }
    }
    let view = bd.read(&doc.transact());
    (doc.transact().encode_state_as_update_v1(&StateVector::default()), extract::plain_text(&view), extract::page_links(&view))
}

/// The id a file Notes stored is named after (`assets/<id>-name.png`).
fn id_of_file(path: &str) -> Option<Id> {
    let name = path.rsplit('/').next()?;
    name.get(..36).filter(|_| name.as_bytes().get(36) == Some(&b'-')).and_then(|id| id.parse().ok())
}

/// Files in sidecar blocks that the cache doesn't know (a cache made afresh gave the files
/// new ids): the file's links name them, in the same order.
fn relink_assets(blocks: &mut [Block], from_file: &[NewBlock], assets: &HashMap<String, Id>) {
    fn paths(blocks: &[NewBlock], out: &mut Vec<String>) {
        for b in blocks {
            if !b.props.asset.is_empty() {
                out.push(b.props.asset.strip_prefix(note_core::import::ASSET_REF).unwrap_or_default().to_owned());
            }
            paths(&b.children, out);
        }
    }
    fn count(blocks: &[Block]) -> usize {
        blocks.iter().map(|b| usize::from(!b.props.asset.is_empty()) + count(&b.children)).sum()
    }
    fn relink(blocks: &mut [Block], linked: &mut std::vec::IntoIter<String>, known: &HashSet<String>, assets: &HashMap<String, Id>) {
        for b in blocks {
            if !b.props.asset.is_empty() {
                let path = linked.next();
                if !known.contains(&b.props.asset)
                    && let Some(id) = path.and_then(|p| assets.get(&p))
                {
                    b.props.asset = id_str(*id);
                }
            }
            relink(&mut b.children, linked, known, assets);
        }
    }
    let mut linked = Vec::new();
    paths(from_file, &mut linked);
    if linked.len() == count(blocks) {
        let known: HashSet<String> = assets.values().map(|id| id_str(*id)).collect();
        relink(blocks, &mut linked.into_iter(), &known, assets);
    }
}

/// Puts a changed file's blocks into a page's body, keeping the blocks that didn't change.
fn apply(blocks: &BlockDoc, txn: &mut yrs::TransactionMut, merged: Vec<Merged>) {
    let view = blocks.read(txn);
    let keep: Vec<String> = merged.iter().filter_map(|m| if let Merged::Keep(id) = m { Some(id.clone()) } else { None }).collect();
    let keep_set: HashSet<&String> = keep.iter().collect();
    for b in &view.blocks {
        if !keep_set.contains(&b.id) {
            blocks.remove(txn, &b.id);
        }
    }
    let current: Vec<String> = blocks.children_of(txn, ROOT).into_iter().map(|(id, _)| id).collect();
    let in_order = current == keep;
    let mut prev: Option<String> = None;
    for m in merged {
        let at = prev.clone().map_or(Placement::Start(ROOT.into()), Placement::After);
        prev = Some(match m {
            Merged::Keep(id) => {
                if !in_order {
                    blocks.move_block(txn, &id, &at);
                }
                id
            }
            Merged::New(nb) => blocks.insert(txn, nb.as_ref(), &at),
        });
    }
    if prev.is_none() {
        blocks.insert(txn, &NewBlock::new(BlockType::Paragraph), &Placement::End(ROOT.into()));
    }
}

/// How a planned page is brought into the cache.
enum Body {
    /// Its sidecar's blocks, exactly (the file is as the sidecar knew it).
    Exact(Vec<Block>),
    /// A changed file: its blocks merged with the old ones.
    Merge(Vec<NewBlock>),
}

struct Planned {
    id: Id,
    parent: Option<Id>,
    base: String,
    inside: bool,
    has_file: bool,
    file_hash: String,
    title: String,
    icon: Option<String>,
    body: Option<Body>,
}

async fn pages(st: &AppState, vault: &Vault, s: &mut Synced, now: &HashMap<String, Seen>, foreign: &HashSet<Id>, first: bool) -> anyhow::Result<()> {
    let ws = vault.workspace();
    let user = vault.user();
    let root = vault.root.clone();
    // Every note, and every other file by name (links to them become uploads).
    let paths: Vec<String> = now.keys().filter(|p| !is_data(p) || p.starts_with(&format!("{}/", layout::ASSETS_DIR))).cloned().collect();
    let zone = st.config.time_zone.as_deref().and_then(note_core::import::zone);
    let (plan, hashes) = tokio::task::spawn_blocking(move || {
        use rayon::prelude::*;
        // Read and fingerprinted on every core.
        let read: Vec<(ImportFile, Option<String>)> = paths
            .into_par_iter()
            .map(|path| {
                let data = if is_md(&path) && !is_data(&path) { read(&root, &path).unwrap_or_default() } else { Vec::new() };
                let h = is_md(&path).then(|| hash(&data));
                (ImportFile { path, data }, h)
            })
            .collect();
        let hashes: HashMap<String, String> = read.iter().filter_map(|(f, h)| h.clone().map(|h| (f.path.clone(), h))).collect();
        let files: Vec<ImportFile> = read.into_iter().map(|(f, _)| f).collect();
        (plan_import(&files, &PlanOptions { zone, now: chrono::Utc::now(), vault: true }), hashes)
    })
    .await?;

    let rows: HashMap<Id, PageRow> = st.db.run(move |c| load_rows(c, ws)).await?.into_iter().map(|r| (r.id, r)).collect();
    let mut by_base: HashMap<String, Id> = s.pages.values().filter(|m| !m.trashed && !m.base.is_empty()).map(|m| (m.base.clone(), m.id)).collect();
    // Pages the cache has that no sidecar knows (a reading cut off before it wrote them): each
    // is the file where the writer would put it. Taken as new, they stayed in the cache beside
    // their files' new pages and were written out empty as "Title (2)".
    let known = |id: &Id| s.pages.get(id).filter(|m| !m.trashed && !m.base.is_empty());
    if rows.values().any(|r| !r.deleted && known(&r.id).is_none()) {
        let tree: Vec<TreePage> = rows.values().filter(|r| !r.deleted).map(|r| TreePage { id: r.id, parent: r.parent, title: &r.title, position: &r.position, base: known(&r.id).map(|m| m.base.as_str()) }).collect();
        for (id, base) in layout::layout(&tree) {
            if known(&id).is_none() {
                by_base.entry(base).or_insert(id);
            }
        }
    }
    // Pages trashed because their file went (deleted in another app): a file put back where
    // it was (from the computer's trash, say) brings the same page back.
    let put_back: HashMap<String, Id> = s.pages.values().filter(|m| m.trashed && !m.has_file && !m.base.is_empty() && !m.base.starts_with(&format!("{}/", layout::TRASH_DIR))).map(|m| (m.base.clone(), m.id)).collect();
    let planned_bases: HashSet<String> = plan.pages.iter().map(|p| base_of(&p.path).0).collect();
    // Files gone from where their sidecar has them: one of them may just have moved.
    let mut moved_from: HashMap<String, Id> = s
        .pages
        .values()
        .filter(|m| !m.trashed && m.has_file && !planned_bases.contains(&m.base))
        .map(|m| (m.file_hash.clone(), m.id))
        .collect();

    // Which page each one is.
    let mut ids: Vec<Id> = Vec::with_capacity(plan.pages.len());
    let mut taken: HashSet<Id> = HashSet::new();
    for p in &plan.pages {
        let (base, _) = base_of(&p.path);
        let h = hashes.get(&p.path).cloned().unwrap_or_default();
        let id = by_base
            .get(&base)
            .copied()
            .filter(|id| !taken.contains(id))
            .or_else(|| hashes.contains_key(&p.path).then(|| moved_from.remove(&h)).flatten())
            .or_else(|| put_back.get(&base).copied().filter(|id| !taken.contains(id) && rows.contains_key(id)))
            .unwrap_or_else(Id::new_v4);
        taken.insert(id);
        ids.push(id);
    }

    // Files linked from the notes that aren't uploads yet.
    let mut assets: HashMap<String, Id> = st
        .db
        .run(move |c| {
            let mut stmt = c.prepare("SELECT path, id FROM assets WHERE workspace_id = ?")?;
            let rows = stmt.query_map([id_str(ws)], |r| Ok((r.get::<_, String>(0)?, db::get_id(r, "id")?)))?.collect::<Result<_, _>>()?;
            Ok(rows)
        })
        .await?;
    let mut owner: HashMap<String, Id> = HashMap::new();
    fn walk(blocks: &[NewBlock], page: Id, owner: &mut HashMap<String, Id>) {
        for b in blocks {
            if let Some(path) = b.props.asset.strip_prefix(note_core::import::ASSET_REF) {
                owner.entry(path.to_owned()).or_insert(page);
            }
            walk(&b.children, page, owner);
        }
    }
    for (p, id) in plan.pages.iter().zip(&ids) {
        walk(&p.blocks, *id, &mut owner);
    }
    let new_assets: Vec<(String, Id)> = plan.assets.iter().filter(|p| !assets.contains_key(*p)).map(|p| (p.clone(), owner.get(p).copied().unwrap_or(ids[0]))).collect();
    if !new_assets.is_empty() {
        let root = vault.root.clone();
        let mut taken: HashSet<Id> = assets.values().copied().collect();
        let rows: Vec<(Id, Id, String, String, String, i64)> = tokio::task::spawn_blocking(move || {
            new_assets
                .into_iter()
                .filter_map(|(path, page)| {
                    let full = files::abs(&root, &path);
                    let size = std::fs::metadata(&full).ok()?.len();
                    let name = note_core::import::asset_file_name(&path);
                    // The first bytes say what a picture is: only those are read.
                    let mut head = [0u8; 16];
                    let n = std::fs::File::open(&full).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).unwrap_or(0);
                    let head = &head[..n];
                    let mime = crate::assets::sniff_image(head).map(str::to_owned).unwrap_or_else(|| mime_guess::from_path(&name).first_or_octet_stream().essence_str().to_owned());
                    // Never served as something that runs (the app shows only safe images).
                    crate::assets::validate_upload(&name, &mime, 0).ok()?;
                    // A file Notes stored is named after its id, which blocks saved in the
                    // sidecars use: it gets that id again (a cache made afresh still shows it).
                    let id = id_of_file(&path).filter(|id| taken.insert(*id)).unwrap_or_else(Id::new_v4);
                    Some((id, page, path, name, mime, size as i64))
                })
                .collect()
        })
        .await?;
        for (id, _, path, ..) in &rows {
            assets.insert(path.clone(), *id);
        }
        st.db
            .write(move |tx| {
                for (id, page, path, name, mime, size) in &rows {
                    tx.execute(
                        "INSERT OR IGNORE INTO assets (id, workspace_id, page_id, path, file_name, mime, size, uploaded_by, created_at) VALUES (?, ?, NULL, ?, ?, ?, ?, ?, ?)",
                        params![id_str(*id), id_str(ws), path, name, mime, size, id_str(user), db::now_ts()],
                    )?;
                    // Its page may not be in the cache yet: tied to it afterwards.
                    let _ = page;
                }
                Ok(())
            })
            .await?;
        // What the database has (a path it knew under another spelling kept its row).
        assets = st
            .db
            .run(move |c| {
                let mut stmt = c.prepare("SELECT path, id FROM assets WHERE workspace_id = ?")?;
                let rows = stmt.query_map([id_str(ws)], |r| Ok((r.get::<_, String>(0)?, db::get_id(r, "id")?)))?.collect::<Result<_, _>>()?;
                Ok(rows)
            })
            .await?;
        let tie: Vec<(Id, Id)> = owner.iter().filter_map(|(p, page)| assets.get(p).map(|a| (*a, *page))).collect();
        st.db
            .write(move |tx| {
                for (asset, page) in tie {
                    tx.execute("UPDATE assets SET page_id = ? WHERE id = ? AND page_id IS NULL AND EXISTS (SELECT 1 FROM pages WHERE id = ?)", params![id_str(page), id_str(asset), id_str(page)])?;
                }
                Ok(())
            })
            .await?;
    }

    // What each page becomes.
    let mut planned: Vec<Planned> = Vec::new();
    for (i, p) in plan.pages.iter().enumerate() {
        let id = ids[i];
        let (base, inside) = base_of(&p.path);
        let has_file = hashes.contains_key(&p.path);
        let file_hash = hashes.get(&p.path).cloned().unwrap_or_default();
        let meta = s.pages.get(&id);
        let same_file = meta.is_some_and(|m| m.base == base && m.inside == inside && m.file_hash == file_hash && m.has_file == has_file && !m.trashed);
        let parent = p.parent.map(|q| ids[q]);
        // In step: the cache may hold newer edits (a move too), which go to the file. That
        // includes the trash: a page trashed (or deleted) here whose file the writer hasn't
        // moved yet. Only a cache filled afresh takes such a page in.
        if same_file && (rows.contains_key(&id) || !first) && !foreign.contains(&id) {
            continue;
        }
        // The title is the file's name, unless the sidecar knows the page under it.
        let known = meta.filter(|m| m.base == base);
        let title = known.map_or_else(|| p.title.clone(), |m| m.title.clone());
        let icon = meta.and_then(|m| m.icon.clone()).or_else(|| p.icon.clone());
        let body = if meta.is_some_and(|m| m.file_hash == file_hash && m.has_file == has_file) {
            let mut blocks: Vec<Block> = meta.map(|m| m.blocks.iter().map(SavedBlock::to_block).collect()).unwrap_or_default();
            relink_assets(&mut blocks, &p.blocks, &assets);
            Body::Exact(blocks)
        } else {
            Body::Merge(p.blocks.iter().map(|b| crate::import_api::resolve_block(b, &ids, &assets)).filter(|b| b.kind != BlockType::Subpage || !b.props.page.is_empty()).collect())
        };
        planned.push(Planned { id, parent, base, inside, has_file, file_hash, title, icon, body: Some(body) });
    }

    // Pages whose file or folder is gone go to the trash (their sidecar says they had one;
    // a page that never had one was made here and isn't written yet).
    let mapped: HashSet<Id> = ids.iter().copied().collect();
    let gone: Vec<Id> = rows.values().filter(|r| !r.deleted && !mapped.contains(&r.id) && s.pages.get(&r.id).is_some_and(|m| !m.trashed && !m.base.is_empty())).map(|r| r.id).collect();

    // Bodies of pages new to the cache, and the old blocks of the others: their states read
    // from the cache in one go, then decoded and made on every core (building documents is
    // most of the work).
    let in_cache: Vec<Id> = planned.iter().filter(|p| p.body.is_some() && rows.contains_key(&p.id)).map(|p| p.id).collect();
    let mut states = st.docs.read_states(st, in_cache).await?;
    // Each page's new body, its state when it is in the cache, else its sidecar's blocks.
    type Job = (Id, Body, Option<Option<Vec<u8>>>, Vec<Block>);
    let mut jobs: Vec<Job> = Vec::new();
    for p in &mut planned {
        let Some(body) = p.body.take() else { continue };
        let state = states.remove(&p.id);
        let old: Vec<Block> = if state.is_some() { Vec::new() } else { s.pages.get(&p.id).map(|m| m.blocks.iter().map(SavedBlock::to_block).collect()).unwrap_or_default() };
        jobs.push((p.id, body, state, old));
    }
    enum Made {
        New(NewBody),
        Edit(Vec<Merged>),
    }
    let made: Vec<(Id, Option<Made>)> = tokio::task::spawn_blocking(move || {
        use rayon::prelude::*;
        jobs.into_par_iter()
            .map(|(id, body, state, old)| {
                let in_cache = state.is_some();
                let old = match state {
                    Some(state) => {
                        let doc = crate::docs::doc_from_state(state.as_deref());
                        BlockDoc::new(&doc).read(&doc.transact()).blocks
                    }
                    None => old,
                };
                let made = match body {
                    Body::Exact(blocks) if !in_cache => Some(Made::New(body_state(&blocks.iter().map(restore_block).collect::<Vec<_>>()))),
                    // Another device's exact blocks for the same text: they replace the body.
                    Body::Exact(blocks) => (old != blocks).then(|| Made::Edit(blocks.iter().map(|b| Merged::New(Box::new(NewBlock { id: None, ..restore_block(b) }))).collect())),
                    Body::Merge(new) => {
                        let merged = merge(&old, new);
                        if in_cache {
                            Some(Made::Edit(merged))
                        } else {
                            let by_id: HashMap<&str, &Block> = old.iter().map(|b| (b.id.as_str(), b)).collect();
                            let blocks: Vec<NewBlock> = merged
                                .into_iter()
                                .filter_map(|m| match m {
                                    Merged::Keep(id) => by_id.get(id.as_str()).map(|b| restore_block(b)),
                                    Merged::New(nb) => Some(*nb),
                                })
                                .collect();
                            Some(Made::New(body_state(&blocks)))
                        }
                    }
                };
                (id, made)
            })
            .collect()
    })
    .await?;
    let mut new_bodies: HashMap<Id, NewBody> = HashMap::new();
    let mut edits: Vec<(Id, Vec<Merged>)> = Vec::new();
    for (id, made) in made {
        match made {
            Some(Made::New(body)) => {
                new_bodies.insert(id, body);
            }
            Some(Made::Edit(merged)) => edits.push((id, merged)),
            None => {}
        }
    }

    // The tree, in one go.
    let metas: HashMap<Id, PageMeta> = planned.iter().filter_map(|p| s.pages.get(&p.id).map(|m| (p.id, m.clone()))).collect();
    let rows2 = rows.clone();
    let plan_rows: Vec<(Id, Option<Id>, String, Option<String>)> = planned.iter().map(|p| (p.id, p.parent, p.title.clone(), p.icon.clone())).collect();
    let gone2 = gone.clone();
    let bodies: Vec<(Id, NewBody)> = new_bodies.into_iter().collect();
    let parent_changes: Vec<(Id, Option<Id>, Option<Id>)> = st
        .db
        .write(move |tx| {
            let mut changes = Vec::new();
            // Each parent's live children in order, with their name order: read once, kept up
            // to date as pages go in (asking for every new page made a large vault quadratic).
            // (name order, position), in order.
            type Children = Vec<(Vec<(u8, usize, String)>, String)>;
            let mut siblings: HashMap<Option<Id>, Children> = HashMap::new();
            fn children_of<'a>(tx: &rusqlite::Transaction, ws: Id, siblings: &'a mut HashMap<Option<Id>, Children>, parent: Option<Id>) -> ApiResult<&'a mut Children> {
                if let std::collections::hash_map::Entry::Vacant(e) = siblings.entry(parent) {
                    let rows: Vec<(String, String)> = match parent {
                        Some(p) => tx.prepare_cached("SELECT title, position FROM pages WHERE parent_id = ? AND deleted_at IS NULL ORDER BY position")?.query_map([id_str(p)], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?,
                        None => tx.prepare_cached("SELECT title, position FROM pages WHERE workspace_id = ? AND parent_id IS NULL AND deleted_at IS NULL ORDER BY position")?.query_map([id_str(ws)], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?,
                    };
                    e.insert(rows.into_iter().map(|(t, p)| (name_order(&t), p)).collect());
                }
                Ok(siblings.get_mut(&parent).expect("just read"))
            }
            for (id, parent, title, icon) in &plan_rows {
                let title: String = title.chars().take(crate::pages::MAX_TITLE).collect();
                let icon = icon.as_deref().filter(|i| note_core::icons::is_valid_page_icon(i));
                let meta = metas.get(id);
                // A page new here goes among its siblings by name (`name_order`), before the
                // first one that sorts after it.
                let mut position = |tx: &rusqlite::Transaction| -> ApiResult<String> {
                    let list = children_of(tx, ws, &mut siblings, *parent)?;
                    let mine = name_order(&title);
                    let pos = match meta.map(|m| m.position.clone()).filter(|p| !p.is_empty()) {
                        Some(p) => p,
                        None => {
                            let at = list.iter().position(|(t, _)| *t > mine).unwrap_or(list.len());
                            let prev = at.checked_sub(1).map(|i| list[i].1.as_str());
                            key_between_lenient(prev, list.get(at).map(|s| s.1.as_str()))
                        }
                    };
                    let at = list.partition_point(|(_, p)| *p < pos);
                    list.insert(at, (mine, pos.clone()));
                    Ok(pos)
                };
                match rows2.get(id) {
                    Some(row) => {
                        if row.parent != *parent {
                            let pos = position(tx)?;
                            tx.execute("UPDATE pages SET parent_id = ?, position = ? WHERE id = ?", params![parent.map(id_str), pos, id_str(*id)])?;
                            changes.push((*id, row.parent, *parent));
                        } else if row.deleted {
                            changes.push((*id, None, *parent));
                        }
                        if row.title != title || row.icon.as_deref() != icon {
                            tx.execute("UPDATE pages SET title = ?, icon = ?, updated_at = ? WHERE id = ?", params![title, icon, db::now_ts(), id_str(*id)])?;
                            crate::search::index_title(tx, *id, &title)?;
                        }
                        if row.deleted {
                            tx.execute("UPDATE pages SET deleted_at = NULL WHERE id = ?", [id_str(*id)])?;
                        }
                    }
                    None => {
                        let pos = position(tx)?;
                        crate::pages::insert_page(tx, *id, ws, *parent, &title, icon, &pos, user, None)?;
                        changes.push((*id, None, *parent));
                        if let Some(m) = meta {
                            if m.daily_root {
                                tx.execute("UPDATE OR IGNORE pages SET daily_root = 1 WHERE id = ?", [id_str(*id)])?;
                            }
                            if let Some(d) = m.daily_date {
                                tx.execute("UPDATE OR IGNORE pages SET daily_date = ? WHERE id = ?", params![date_str(d), id_str(*id)])?;
                            }
                        }
                    }
                }
            }
            let now = db::now_ts();
            for id in &gone2 {
                tx.execute("UPDATE pages SET deleted_at = ? WHERE id = ? AND deleted_at IS NULL", params![now, id_str(*id)])?;
            }
            // Bodies of the new pages in the same transaction (a reading cut off between the two
            // left pages without their text), and their links once every page is there.
            for (id, (state, text, _)) in &bodies {
                crate::docs::store_state(tx, *id, state)?;
                tx.prepare_cached("UPDATE pages SET content_text = ? WHERE id = ?")?.execute(params![text, id_str(*id)])?;
                crate::search::index_body(tx, *id, text)?;
            }
            for (id, (_, _, links)) in &bodies {
                for target in links {
                    if *target != id.to_string() {
                        // Cached: preparing it for each of a large vault's links took seconds.
                        tx.prepare_cached("INSERT OR IGNORE INTO page_links (workspace_id, source_id, target_id) SELECT ?, ?, id FROM pages WHERE id = ? AND workspace_id = ?")?.execute(params![id_str(ws), id_str(*id), target, id_str(ws)])?;
                    }
                }
            }
            Ok(changes)
        })
        .await?;
    // Changed files into their bodies, and sub-page blocks after the tree: each page's
    // changes in order, all pages at once.
    let mut changes: HashMap<Id, Vec<crate::docs::Edit>> = HashMap::new();
    // Sub-page blocks to add, by parent: added together, after the page's other changes.
    let mut adds: HashMap<Id, Vec<Id>> = HashMap::new();
    for (id, merged) in edits {
        changes.entry(id).or_default().push(Box::new(move |blocks, txn| apply(blocks, txn, merged)));
    }
    for (id, from, to) in parent_changes {
        if let Some(from) = from
            && Some(from) != to
        {
            changes.entry(from).or_default().push(Box::new(move |blocks, txn| crate::docs::remove_subpage(blocks, txn, id)));
        }
        if let Some(to) = to {
            adds.entry(to).or_default().push(id);
        }
    }
    for id in gone.iter().copied() {
        if let Some(parent) = rows.get(&id).and_then(|r| r.parent) {
            changes.entry(parent).or_default().push(Box::new(move |blocks, txn| crate::docs::remove_subpage(blocks, txn, id)));
        }
    }
    for (parent, children) in adds {
        changes.entry(parent).or_default().push(Box::new(move |blocks, txn| crate::docs::insert_subpages(blocks, txn, &children, false)));
    }
    let changes: Vec<(Id, crate::docs::Edit)> = changes
        .into_iter()
        .map(|(id, edits)| {
            let all: crate::docs::Edit = Box::new(move |blocks, txn| {
                for edit in edits {
                    edit(blocks, txn);
                }
            });
            (id, all)
        })
        .collect();
    st.docs.edit_many(st, changes).await?;
    for id in &gone {
        if let Some(m) = s.pages.get_mut(id) {
            m.has_file = false;
            m.trashed = true;
            m.parent = rows.get(id).and_then(|r| r.parent);
        }
    }
    st.docs.flush(st, false).await;
    // Pages written elsewhere render as their files read: remember that, so the files stay
    // as they are until the page is edited here.
    for p in &planned {
        let meta = s.pages.entry(p.id).or_default();
        meta.id = p.id;
        meta.base = p.base.clone();
        meta.inside = p.inside;
        meta.has_file = p.has_file;
        meta.trashed = false;
    }
    // Each page as its file now reads, in its sidecar: the states read in one go, then
    // decoded, rendered and saved on every core.
    let ctx = Context::load(st, vault, s).await?;
    let mut states = st.docs.read_states(st, planned.iter().map(|p| p.id).collect()).await?;
    let jobs: Vec<(Planned, Option<Vec<u8>>)> = planned.into_iter().map(|p| { let state = states.remove(&p.id).flatten(); (p, state) }).collect();
    let root = vault.root.clone();
    let saved: Vec<(PageMeta, std::io::Result<Seen>)> = tokio::task::spawn_blocking(move || {
        use rayon::prelude::*;
        let refs = ctx.refs();
        jobs.into_par_iter()
            .map(|(p, state)| {
                let doc = crate::docs::doc_from_state(state.as_deref());
                let blocks = BlockDoc::new(&doc).read(&doc.transact()).blocks;
                let file = layout::file_of(&p.base, p.inside);
                let rendered = hash(render_page(&ctx, &refs, &blocks, &file).as_bytes());
                let row = ctx.rows.get(&p.id);
                let meta = PageMeta {
                    id: p.id,
                    title: row.map_or(p.title, |r| r.title.clone()),
                    icon: row.and_then(|r| r.icon.clone()),
                    position: row.map(|r| r.position.clone()).unwrap_or_default(),
                    parent: None,
                    base: p.base,
                    has_file: p.has_file,
                    inside: p.inside,
                    trashed: false,
                    daily_root: row.is_some_and(|r| r.daily_root),
                    daily_date: row.and_then(|r| r.daily_date),
                    file_hash: p.file_hash,
                    rendered_hash: rendered,
                    blocks: blocks.iter().map(SavedBlock::from).collect(),
                };
                let seen = save_json(&root, &layout::page_meta_path(p.id), &meta).map_err(std::io::Error::other);
                (meta, seen)
            })
            .collect()
    })
    .await?;
    let wrote = !saved.is_empty();
    for (meta, seen) in saved {
        s.seen.insert(layout::page_meta_path(meta.id), seen?);
        s.pages.insert(meta.id, meta);
    }
    for id in &gone {
        if let Some(m) = s.pages.get(id) {
            let seen = save_json(&vault.root, &layout::page_meta_path(*id), m)?;
            s.seen.insert(layout::page_meta_path(*id), seen);
        }
    }
    if wrote || !gone.is_empty() || first {
        notify(st, vault, [Topic::Pages { workspace: ws }, Topic::Links { workspace: ws }]);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The calendar and health logs
// ---------------------------------------------------------------------------

/// The page files by path (for links in `Calendar.md`).
fn page_by_file(ctx: &Context) -> HashMap<String, Id> {
    ctx.files.iter().map(|(id, f)| (f.clone(), *id)).collect()
}

/// An event as `Calendar.md` holds it: what a row read back from it compares by.
fn event_key(input: &EventInput) -> String {
    serde_json::to_string(&(&input.title, input.all_day, input.starts_at, input.ends_at, input.start_date, input.end_date, input.page_id)).unwrap_or_default()
}

fn read_events(md: &str, files: &HashMap<String, Id>) -> Vec<EventInput> {
    data::parse_calendar(md)
        .into_iter()
        .map(|row| {
            let mut input = row.input;
            input.page_id = row.link.as_deref().map(percent_decode).and_then(|l| files.get(&l).copied());
            input
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The key of an event as written and read back.
fn written_key(ctx: &Context, e: &CalendarEvent, files: &HashMap<String, Id>) -> String {
    let md = note_core::export::calendar_markdown(std::slice::from_ref(e), &ctx.files, &ctx.export_pages);
    read_events(&md, files).first().map(event_key).unwrap_or_default()
}

/// The combined [`hash`] of data files (empty when none exists).
pub(super) fn data_hash_of(root: &Path, paths: &[&str]) -> String {
    let parts: Vec<String> = paths.iter().map(|p| read(root, p).map(|d| hash(&d)).unwrap_or_default()).collect();
    if parts.iter().all(String::is_empty) { String::new() } else { hash(parts.join(",").as_bytes()) }
}

async fn calendar(st: &AppState, vault: &Vault, s: &mut Synced) -> anyhow::Result<()> {
    let ws = vault.workspace();
    let user = vault.user();
    if let Some(meta) = read_json::<DataMeta<CalendarEvent>>(&vault.root, layout::CALENDAR_META) {
        s.calendar = meta;
    }
    let file_hash = data_hash_of(&vault.root, &[CALENDAR_FILE]);
    let events = st.db.run(move |c| crate::calendar::all_events(c, ws)).await?;
    let ctx = Context::load(st, vault, s).await?;
    let files = page_by_file(&ctx);
    let target: Vec<CalendarEvent> = if file_hash == s.calendar.file_hash {
        // The file is as last synced: the sidecar has the events exactly (colours too).
        // Without one, the cache's events aren't written yet.
        if s.calendar.items.is_empty() { events.clone() } else { s.calendar.items.clone() }
    } else {
        let md = read(&vault.root, CALENDAR_FILE).map(|d| String::from_utf8_lossy(&d).into_owned()).unwrap_or_default();
        let rows = read_events(&md, &files);
        let old = if events.is_empty() { s.calendar.items.clone() } else { events.clone() };
        let old_keys: Vec<String> = old.iter().map(|e| written_key(&ctx, e, &files)).collect();
        let new_keys: Vec<String> = rows.iter().map(event_key).collect();
        layout::pair(&old_keys, &new_keys)
            .into_iter()
            .zip(rows)
            .filter_map(|(m, input)| match m {
                Some(i) => Some(old[i].clone()),
                None => {
                    let input = note_core::calendar::validate_event(&input).ok()?;
                    Some(CalendarEvent {
                        id: Id::new_v4(),
                        workspace_id: ws,
                        title: input.title,
                        all_day: input.all_day,
                        starts_at: input.starts_at,
                        ends_at: input.ends_at,
                        start_date: input.start_date,
                        end_date: input.end_date,
                        page_id: input.page_id,
                        color: EventColor::default(),
                        created_by: Some(user),
                    })
                }
            })
            .collect()
    };
    let same = {
        let mut a: Vec<_> = events.iter().map(|e| e.id).collect();
        let mut b: Vec<_> = target.iter().map(|e| e.id).collect();
        a.sort();
        b.sort();
        a == b && target.iter().all(|t| events.iter().any(|e| e == t))
    };
    if !same {
        let target2 = target.clone();
        let live: HashSet<Id> = ctx.rows.keys().copied().collect();
        st.db
            .write(move |tx| {
                tx.execute("DELETE FROM calendar_events WHERE workspace_id = ?", [id_str(ws)])?;
                let now = db::now_ts();
                for e in &target2 {
                    tx.execute(
                        "INSERT INTO calendar_events (id, workspace_id, title, all_day, starts_at, ends_at, start_date, end_date, page_id, color, created_by, created_at, updated_at)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                        params![
                            id_str(e.id),
                            id_str(ws),
                            e.title,
                            e.all_day as i64,
                            e.starts_at.map(db::ts),
                            e.ends_at.map(db::ts),
                            e.start_date.map(date_str),
                            e.end_date.map(date_str),
                            e.page_id.filter(|p| live.contains(p)).map(id_str),
                            e.color.as_str(),
                            id_str(user),
                            now,
                            now
                        ],
                    )
                    .map_err(AppError::from)?;
                }
                Ok(())
            })
            .await?;
        notify(st, vault, [Topic::Calendar { workspace: ws }]);
    }
    let md = note_core::export::calendar_markdown(&target, &ctx.files, &ctx.export_pages);
    s.calendar = DataMeta { file_hash, rendered_hash: hash(md.as_bytes()), items: target };
    let seen = save_json(&vault.root, layout::CALENDAR_META, &s.calendar)?;
    s.seen.insert(layout::CALENDAR_META.into(), seen);
    Ok(())
}

/// A health row as the logs hold it.
fn health_key(input: &note_core::api::HealthInput) -> String {
    serde_json::to_string(input).unwrap_or_default()
}

fn read_health(root: &Path, zone: Option<chrono_tz::Tz>) -> Vec<note_core::api::HealthInput> {
    let mut out = Vec::new();
    for (kind, path) in HEALTH_FILES {
        if let Some(d) = read(root, path) {
            out.extend(data::parse_health(kind, &String::from_utf8_lossy(&d), zone).0.into_iter().map(|r| r.input));
        }
    }
    out
}

async fn health(st: &AppState, vault: &Vault, s: &mut Synced) -> anyhow::Result<()> {
    let ws = vault.workspace();
    let user = vault.user();
    if let Some(meta) = read_json::<DataMeta<HealthEntry>>(&vault.root, layout::HEALTH_META) {
        s.health = meta;
    }
    let paths: Vec<&str> = HEALTH_FILES.iter().map(|(_, p)| *p).collect();
    let file_hash = data_hash_of(&vault.root, &paths);
    let entries = st.db.run(move |c| crate::health::all_entries(c, ws)).await?;
    let zone = st.config.time_zone.as_deref().and_then(note_core::import::zone);
    let names: HashMap<Id, String> = HashMap::from([(user, String::new())]);
    let target: Vec<HealthEntry> = if file_hash == s.health.file_hash {
        if s.health.items.is_empty() { entries.clone() } else { s.health.items.iter().cloned().map(|e| HealthEntry { user_id: user, workspace_id: ws, ..e }).collect() }
    } else {
        let rows = read_health(&vault.root, zone);
        let old = if entries.is_empty() { s.health.items.clone() } else { entries.clone() };
        // Each old entry as it reads back from its own row.
        let old_keys: Vec<String> = old
            .iter()
            .map(|e| {
                let (kind, path) = HEALTH_FILES[match e.data.kind() {
                    HealthKind::Sleep => 0,
                    HealthKind::Meal => 1,
                    HealthKind::Workout => 2,
                }];
                note_core::export::health_markdown(std::slice::from_ref(e), &names)
                    .into_iter()
                    .find(|(f, _)| f == path)
                    .and_then(|(_, md)| data::parse_health(kind, &md, zone).0.into_iter().next())
                    .map(|r| health_key(&r.input))
                    .unwrap_or_default()
            })
            .collect();
        let new_keys: Vec<String> = rows.iter().map(health_key).collect();
        layout::pair(&old_keys, &new_keys)
            .into_iter()
            .zip(rows)
            .filter_map(|(m, input)| match m {
                Some(i) => Some(HealthEntry { user_id: user, workspace_id: ws, ..old[i].clone() }),
                None => {
                    let input = note_core::health::validate_input(&input).ok()?;
                    Some(HealthEntry { id: Id::new_v4(), workspace_id: ws, user_id: user, date: input.date, note: input.note, created_at: db::now(), data: input.data })
                }
            })
            .collect()
    };
    let same = entries.len() == target.len() && target.iter().all(|t| entries.iter().any(|e| e == t));
    if !same {
        let target2 = target.clone();
        st.db
            .write(move |tx| {
                tx.execute("DELETE FROM health_entries WHERE workspace_id = ?", [id_str(ws)])?;
                for e in &target2 {
                    tx.execute(
                        "INSERT INTO health_entries (id, workspace_id, user_id, kind, date, note, data, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                        params![
                            id_str(e.id),
                            id_str(ws),
                            id_str(user),
                            e.data.kind().as_str(),
                            date_str(e.date),
                            e.note,
                            serde_json::to_string(&e.data).map_err(AppError::internal)?,
                            db::ts(e.created_at),
                            db::now_ts()
                        ],
                    )?;
                }
                Ok(())
            })
            .await?;
        notify(st, vault, [Topic::Health { workspace: ws }]);
    }
    let names = super::write::member_names(st, vault).await?;
    let rendered: String = note_core::export::health_markdown(&target, &names).into_iter().map(|(_, md)| md).collect();
    s.health = DataMeta { file_hash, rendered_hash: hash(rendered.as_bytes()), items: target };
    let seen = save_json(&vault.root, layout::HEALTH_META, &s.health)?;
    s.seen.insert(layout::HEALTH_META.into(), seen);
    Ok(())
}

/// Foods from `.notes/foods.json`, which another device (or an earlier cache) wrote.
async fn foods(st: &AppState, vault: &Vault, s: &mut Synced) -> anyhow::Result<()> {
    let Some(meta) = read_json::<DataMeta<note_core::api::Food>>(&vault.root, layout::FOODS_META) else { return Ok(()) };
    let ws = vault.workspace();
    let current = st.db.run(move |c| crate::health::all_foods(c, ws)).await?;
    let wanted: Vec<note_core::api::Food> = meta.items.iter().cloned().map(|f| note_core::api::Food { workspace_id: ws, ..f }).collect();
    if !wanted.is_empty() && wanted != current {
        let rows = wanted.clone();
        st.db
            .write(move |tx| {
                tx.execute("DELETE FROM health_foods WHERE workspace_id = ?", [id_str(ws)])?;
                let now = db::now_ts();
                for f in &rows {
                    tx.execute(
                        "INSERT INTO health_foods (id, workspace_id, created_by, name, brand, unit, serving_amount, nutrients, created_at, updated_at) VALUES (?, ?, NULL, ?, ?, ?, ?, ?, ?, ?)",
                        params![id_str(f.id), id_str(ws), f.name, f.brand, f.unit.as_str(), f.serving_amount, serde_json::to_string(&f.nutrients).map_err(AppError::internal)?, now, now],
                    )?;
                }
                Ok(())
            })
            .await?;
        notify(st, vault, [Topic::Foods { workspace: ws }]);
    }
    s.foods = DataMeta { items: wanted, ..meta };
    Ok(())
}

/// The workspace's name, icon and favorites from `.notes/vault.json`.
async fn workspace_meta(st: &AppState, vault: &Vault, s: &mut Synced) -> anyhow::Result<()> {
    let Some(meta) = read_json::<VaultMeta>(&vault.root, layout::VAULT_META) else { return Ok(()) };
    let ws = vault.workspace();
    let user = vault.user();
    let m = meta.clone();
    let changed = st
        .db
        .write(move |tx| {
            let mut changed = false;
            if !m.name.trim().is_empty() {
                changed |= tx.execute("UPDATE workspaces SET name = ?, icon = ? WHERE id = ? AND (name <> ? OR icon IS NOT ?)", params![m.name, m.icon, id_str(ws), m.name, m.icon])? > 0;
            }
            let mut stmt = tx.prepare("SELECT page_id FROM favorites WHERE user_id = ? ORDER BY created_at, rowid")?;
            let now: Vec<Id> = stmt.query_map([id_str(user)], |r| db::get_id(r, "page_id"))?.collect::<Result<_, _>>()?;
            drop(stmt);
            if now != m.favorites {
                changed = true;
                tx.execute("DELETE FROM favorites WHERE user_id = ?", [id_str(user)])?;
                for page in &m.favorites {
                    tx.execute(
                        "INSERT OR IGNORE INTO favorites (user_id, page_id, created_at) SELECT ?, id, ? FROM pages WHERE id = ?",
                        params![id_str(user), db::now_ts(), id_str(*page)],
                    )?;
                }
            }
            Ok(changed)
        })
        .await?;
    if changed {
        notify(st, vault, [Topic::Workspaces, Topic::Favorites]);
    }
    s.meta = meta;
    Ok(())
}
