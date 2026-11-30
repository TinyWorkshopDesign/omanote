#[cfg(target_os = "android")]
mod android_tls;
mod ocr;
mod theme;
mod timer;
#[cfg(desktop)]
mod update;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use omanote_core::api::JoplinServer;
use omanote_core::config::Config;
use omanote_core::e2ee::KeyRing;
use omanote_core::secrets;
use omanote_core::store::{Folder, Note, NoteSummary, Store, TrashItem};
use omanote_core::sync::{unlock_keys, SyncInfo, SyncReport, Synchronizer};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(mobile)]
const CLIENT_TYPE: i64 = omanote_core::api::LOCK_CLIENT_MOBILE;
#[cfg(not(mobile))]
const CLIENT_TYPE: i64 = omanote_core::api::LOCK_CLIENT_DESKTOP;

// Errors reach the UI as `CODE` or `CODE|detail`; the UI translates the code.
const E_LOGIN: &str = "LOGIN_FAILED";
const E_E2EE_REQUIRED: &str = "E2EE_REQUIRED";
const E_BAD_MASTER: &str = "BAD_MASTER_PASSWORD";
const E_SYNC_FIRST: &str = "SYNC_FIRST";
const E_NO_NOTEBOOK: &str = "NO_NOTEBOOK";
const E_ROOT_NOTEBOOK: &str = "ROOT_NOTEBOOK";
const E_LOGIN_REFUSED: &str = "LOGIN_REFUSED";
const E_E2EE_OFF: &str = "E2EE_DISABLED_REMOTELY";

#[derive(Default)]
struct SyncCtx {
    api: Option<JoplinServer>,
    keys: KeyRing,
    info: Option<SyncInfo>,
    /// The server refused the saved password: the background sync waits for the user
    /// (a new password in Settings, or a sync started by hand). Joplin Server blocks an
    /// account for an hour after 10 failed logins, for every device.
    login_refused: bool,
}

struct AppState {
    dir: PathBuf,
    store: Arc<Mutex<Store>>,
    config: Mutex<Config>,
    sync: tokio::sync::Mutex<SyncCtx>,
    /// (e2ee enabled, keys locked) as last seen, so the UI never waits for a
    /// running sync (which may itself wait on network or a keychain prompt).
    e2ee_state: Mutex<(bool, bool)>,
    timer: Mutex<Option<timer::Timer>>,
    /// UI language, for the few strings produced by Rust (notifications).
    lang: Mutex<String>,
    /// Note requested with `omanote --open <id>` at launch, picked up by the UI once ready.
    launch_note: Mutex<Option<String>>,
}

impl AppState {
    fn db(&self) -> std::sync::MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    fn save_config(&self, c: Config) -> Result<(), String> {
        c.save(&self.dir).map_err(err)?;
        *self.config.lock().unwrap() = c;
        Ok(())
    }

    fn root_tree(&self) -> Result<Vec<String>, String> {
        let cfg = self.config();
        if cfg.root_folder_id.is_empty() {
            return Ok(vec![]);
        }
        // "" is Joplin's top level: its subtree is every notebook.
        self.db().folder_subtree(cfg.tree_root()).map_err(err)
    }
}

fn e2ee_flags(ctx: &SyncCtx) -> (bool, bool) {
    let e2ee = ctx.info.as_ref().map(|i| i.e2ee_enabled()).unwrap_or(false);
    (e2ee, e2ee && ctx.keys.active_id.is_none())
}

/// Keychain reads can block (macOS may show an authorization prompt): keep them
/// off the async runtime threads.
async fn secret(dir: &std::path::Path, key: &'static str) -> Option<String> {
    let dir = dir.to_path_buf();
    tauri::async_runtime::spawn_blocking(move || secrets::get(&dir, key)).await.ok().flatten()
}

/// Appends problems (items skipped by a sync, failed downloads) to
/// `<data dir>/sync-errors.log`, keeping the last ~500 lines, so they can be
/// diagnosed instead of silently disappearing.
fn log_errors(dir: &std::path::Path, context: &str, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let path = dir.join("sync-errors.log");
    let mut all: Vec<String> = std::fs::read_to_string(&path)
        .map(|s| s.lines().map(String::from).collect())
        .unwrap_or_default();
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    all.extend(lines.iter().map(|l| format!("{stamp} [{context}] {l}")));
    let start = all.len().saturating_sub(500);
    let _ = omanote_core::private_fs::write(&path, (all[start..].join("\n") + "\n").as_bytes());
}

/// Drops the local copy of an account (logout, switching server/account): the
/// store with its attachment files, and the sync log, which names that account's
/// items and quotes the server's messages.
fn forget_account(state: &AppState) -> Result<(), String> {
    state.db().reset().map_err(err)?;
    match std::fs::remove_file(state.dir.join("sync-errors.log")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(err(e)),
        _ => Ok(()),
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn now_ms() -> i64 {
    omanote_core::item::now_ms()
}

#[derive(Serialize)]
struct Status {
    configured: bool,
    server_url: String,
    email: String,
    root_folder_id: String,
    e2ee: bool,
    locked: bool,
    hotkey: String,
    mobile: bool,
    /// "macos", "linux", "ios", "android", …
    platform: &'static str,
    /// Running on Omarchy (the global hotkey is then a Hyprland binding).
    omarchy: bool,
    /// Local mode: no Joplin Server connected, notes stay on this device.
    local: bool,
    /// Showing every Joplin notebook (tree root ""), not just the working one.
    whole_joplin: bool,
    data_dir: String,
    /// An iPad (UIKit's idiom), whatever its screen size: the native PencilKit
    /// canvas is used only there. A foldable iPhone stays a phone when open.
    tablet: bool,
    /// The server refused the saved password (`SyncCtx::login_refused`).
    login_refused: bool,
    /// E2EE was turned off on the server after this device synced with it on; nothing
    /// syncs until the user accepts it (`accept_e2ee_off`).
    e2ee_off_pending: bool,
}

/// Set once at startup on the main thread (UIKit is read there).
static TABLET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

#[cfg(target_os = "ios")]
fn detect_ipad() -> bool {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    // SAFETY: UIDevice is always available in a UIKit app; called on the main thread.
    unsafe {
        let device: *mut AnyObject = msg_send![class!(UIDevice), currentDevice];
        if device.is_null() {
            return false;
        }
        let idiom: isize = msg_send![device, userInterfaceIdiom];
        idiom == 1 // UIUserInterfaceIdiomPad
    }
}

#[derive(Serialize, Clone)]
struct SyncEvent {
    state: &'static str,
    message: String,
    report: Option<SyncReport>,
}

// ---------------------------------------------------------------------------
// Sync
// ---------------------------------------------------------------------------

/// A sync the user asked for (or one that follows an action of theirs).
async fn do_sync(app: &AppHandle) -> Result<Option<SyncReport>, String> {
    run_sync(app, false, false).await
}

/// The sync errors the UI explains itself reach it as codes.
fn sync_error_text(e: &omanote_core::Error) -> String {
    match e {
        omanote_core::Error::LoginRefused(m) => format!("{E_LOGIN_REFUSED}|{m}"),
        omanote_core::Error::E2eeDisabledRemotely => E_E2EE_OFF.into(),
        e => e.to_string(),
    }
}

/// `reupload`: Joplin's "re-upload local data" (waits for a running sync to finish).
/// `auto`: the periodic background sync, which never retries a refused login.
async fn run_sync(app: &AppHandle, reupload: bool, auto: bool) -> Result<Option<SyncReport>, String> {
    let state = app.state::<AppState>();
    let mut ctx = if reupload {
        state.sync.lock().await
    } else {
        let Ok(ctx) = state.sync.try_lock() else {
            return Ok(None); // already syncing
        };
        ctx
    };
    let cfg = state.config();
    if cfg.server_url.is_empty() || (auto && ctx.login_refused) {
        return Ok(None);
    }
    if ctx.api.is_none() {
        let Some(pw) = secret(&state.dir, secrets::SERVER_PASSWORD).await else { return Ok(None) };
        ctx.api = Some(JoplinServer::new(&cfg.server_url, &cfg.email, &pw));
    }

    let _ = app.emit("sync-status", SyncEvent { state: "syncing", message: String::new(), report: None });

    let SyncCtx { api, keys, info, .. } = &mut *ctx;
    let mut sync = Synchronizer {
        api: api.as_mut().unwrap(),
        store: &state.store,
        keys,
        client_id: cfg.client_id.clone(),
        client_type: CLIENT_TYPE,
    };

    let result = async {
        let fetched = sync.fetch_info().await?;
        if fetched.e2ee_enabled() && sync.keys.active_id.is_none() {
            if let Some(master) = secret(&state.dir, secrets::MASTER_PASSWORD).await {
                unlock_keys(&fetched, &master, sync.keys);
            }
        }
        *info = Some(fetched);
        if reupload {
            sync.reupload_all().await
        } else {
            sync.sync().await
        }
    }
    .await;
    ctx.login_refused = matches!(result, Err(omanote_core::Error::LoginRefused(_)));
    *state.e2ee_state.lock().unwrap() = e2ee_flags(&ctx);

    match result {
        Ok(report) => {
            log_errors(&state.dir, "sync", &report.errors);
            let changed = report.downloaded + report.deleted_local + report.conflicts > 0;
            let _ = app.emit(
                "sync-status",
                SyncEvent { state: "idle", message: String::new(), report: Some(report.clone()) },
            );
            if changed {
                let _ = app.emit("data-changed", ());
            }
            Ok(Some(report))
        }
        Err(e) => {
            log_errors(&state.dir, "sync", &[e.to_string()]);
            let text = sync_error_text(&e);
            let _ = app.emit("sync-status", SyncEvent { state: "error", message: text.clone(), report: None });
            Err(text)
        }
    }
}

fn spawn_sync(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = do_sync(&app).await;
    });
}

// ---------------------------------------------------------------------------
// Account & notebooks
// ---------------------------------------------------------------------------

/// Omarchy installed from its packages (stable `omarchy` and `omarchy-dev` alike) lives
/// in `/usr/share/omarchy` and exports that as `OMARCHY_PATH`; installs made from the
/// git checkout keep it in `~/.local/share/omarchy`.
fn is_omarchy() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let from_env = std::env::var_os("OMARCHY_PATH").map(PathBuf::from).filter(|p| p.is_absolute());
    let in_home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/omarchy"));
    any_dir([from_env, Some(PathBuf::from("/usr/share/omarchy")), in_home])
}

fn any_dir(candidates: impl IntoIterator<Item = Option<PathBuf>>) -> bool {
    candidates.into_iter().flatten().any(|d| d.is_dir())
}

#[tauri::command]
async fn get_status(state: State<'_, AppState>) -> Result<Status, String> {
    let c = state.config();
    let (e2ee, locked, login_refused) = match state.sync.try_lock() {
        Ok(ctx) => {
            let flags = e2ee_flags(&ctx);
            *state.e2ee_state.lock().unwrap() = flags;
            (flags.0, flags.1, ctx.login_refused)
        }
        Err(_) => {
            let (e2ee, locked) = *state.e2ee_state.lock().unwrap();
            (e2ee, locked, false)
        }
    };
    let e2ee_off_pending = omanote_core::sync::e2ee_off_pending(&state.db()).unwrap_or(false);
    Ok(Status {
        configured: c.is_configured(),
        local: c.server_url.is_empty(),
        whole_joplin: c.whole_joplin,
        server_url: c.server_url,
        email: c.email,
        root_folder_id: c.root_folder_id,
        e2ee,
        locked,
        hotkey: c.hotkey,
        mobile: cfg!(mobile),
        platform: std::env::consts::OS,
        omarchy: is_omarchy(),
        data_dir: state.dir.display().to_string(),
        tablet: TABLET.get().copied().unwrap_or(false),
        login_refused,
        e2ee_off_pending,
    })
}

#[tauri::command]
fn set_language(state: State<'_, AppState>, lang: String) {
    *state.lang.lock().unwrap() = lang;
}

#[tauri::command]
async fn setup(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: String,
    email: String,
    password: String,
    master_password: Option<String>,
) -> Result<(), String> {
    let server_url = server_url.trim().trim_end_matches('/').to_string();
    let mut api = JoplinServer::new(&server_url, email.trim(), &password);
    api.login().await.map_err(|e| format!("{E_LOGIN}|{e}"))?;

    let mut keys = KeyRing::new();
    let info = {
        let mut sync = Synchronizer {
            api: &mut api,
            store: &state.store,
            keys: &mut keys,
            client_id: String::new(),
            client_type: CLIENT_TYPE,
        };
        sync.fetch_info().await.map_err(err)?
    };
    let master = master_password.filter(|m| !m.is_empty());
    if info.e2ee_enabled() {
        let Some(m) = &master else {
            return Err(E_E2EE_REQUIRED.into());
        };
        unlock_keys(&info, m, &mut keys);
        if keys.active_id.is_none() {
            return Err(E_BAD_MASTER.into());
        }
    }

    let mut cfg = state.config();
    // Switching from one server/account to another drops the old local copy.
    // Coming from local mode (no server yet) keeps the notes: they are uploaded.
    let server_changed = !cfg.server_url.is_empty() && (cfg.server_url != server_url || cfg.email != email.trim());
    if server_changed {
        forget_account(&state)?;
        cfg.root_folder_id.clear();
    }
    cfg.local_only = false;
    cfg.server_url = server_url;
    cfg.email = email.trim().to_string();
    if cfg.client_id.is_empty() {
        cfg.client_id = omanote_core::item::new_id();
    }
    secrets::set(&state.dir, secrets::SERVER_PASSWORD, Some(&password))?;
    secrets::set(&state.dir, secrets::MASTER_PASSWORD, master.as_deref())?;
    state.save_config(cfg)?;

    {
        let mut ctx = state.sync.lock().await;
        *ctx = SyncCtx { api: Some(api), keys, info: Some(info), login_refused: false };
        *state.e2ee_state.lock().unwrap() = e2ee_flags(&ctx);
    }
    do_sync(&app).await?;
    Ok(())
}

#[tauri::command]
async fn unlock(app: AppHandle, state: State<'_, AppState>, master_password: String) -> Result<(), String> {
    {
        let mut guard = state.sync.lock().await;
        let ctx = &mut *guard;
        let info = ctx.info.clone().ok_or(E_SYNC_FIRST)?;
        unlock_keys(&info, &master_password, &mut ctx.keys);
        if ctx.keys.active_id.is_none() {
            return Err(E_BAD_MASTER.into());
        }
        *state.e2ee_state.lock().unwrap() = e2ee_flags(ctx);
    }
    secrets::set(&state.dir, secrets::MASTER_PASSWORD, Some(&master_password))?;
    spawn_sync(&app);
    Ok(())
}

#[tauri::command]
async fn logout(state: State<'_, AppState>) -> Result<(), String> {
    *state.sync.lock().await = SyncCtx::default();
    *state.e2ee_state.lock().unwrap() = (false, false);
    secrets::set(&state.dir, secrets::SERVER_PASSWORD, None)?;
    secrets::set(&state.dir, secrets::MASTER_PASSWORD, None)?;
    forget_account(&state)?;
    let mut cfg = state.config();
    cfg.server_url.clear();
    cfg.email.clear();
    cfg.root_folder_id.clear();
    cfg.local_only = false;
    state.save_config(cfg)
}

/// Starts without a Joplin Server: creates a local notebook and works offline.
#[tauri::command]
fn use_local(state: State<'_, AppState>, notebook: String) -> Result<String, String> {
    let title = if notebook.trim().is_empty() { "Omanote" } else { notebook.trim() };
    let mut cfg = state.config();
    if cfg.root_folder_id.is_empty() {
        cfg.root_folder_id = state.db().create_folder(title, "").map_err(err)?.id;
    }
    if cfg.client_id.is_empty() {
        cfg.client_id = omanote_core::item::new_id();
    }
    cfg.local_only = true;
    let id = cfg.root_folder_id.clone();
    state.save_config(cfg)?;
    Ok(id)
}

#[tauri::command]
async fn sync_now(app: AppHandle) -> Result<Option<SyncReport>, String> {
    do_sync(&app).await
}

/// Repair: re-examine every item on the server and fetch what is missing.
#[tauri::command]
async fn resync_all(app: AppHandle, state: State<'_, AppState>) -> Result<Option<SyncReport>, String> {
    state.db().reset_delta().map_err(err)?;
    do_sync(&app).await
}

/// Repair for a server that lost data: sends every local item again, like Joplin
/// desktop's "Re-upload local data to sync target".
#[tauri::command]
async fn reupload_local(app: AppHandle) -> Result<Option<SyncReport>, String> {
    run_sync(&app, true, false).await
}

/// The user confirms that end-to-end encryption was turned off on purpose (in another
/// Joplin app): syncing resumes without encryption.
#[tauri::command]
async fn accept_e2ee_off(app: AppHandle, state: State<'_, AppState>) -> Result<Option<SyncReport>, String> {
    omanote_core::sync::accept_e2ee_off(&state.db()).map_err(err)?;
    do_sync(&app).await
}

/// Chooses (or creates) the Joplin notebook Omanote works in. It can be
/// changed at any time: notes stay where they are in Joplin.
#[tauri::command]
fn set_root_folder(app: AppHandle, state: State<'_, AppState>, folder_id: Option<String>, new_title: Option<String>) -> Result<String, String> {
    let id = match (folder_id, new_title) {
        (Some(id), _) if !id.is_empty() => id,
        (_, Some(t)) if !t.trim().is_empty() => state.db().create_folder(&t, "").map_err(err)?.id,
        _ => return Err(E_NO_NOTEBOOK.into()),
    };
    let mut cfg = state.config();
    cfg.root_folder_id = id.clone();
    cfg.whole_joplin = false;
    state.save_config(cfg)?;
    spawn_sync(&app);
    Ok(id)
}

/// In "all of Joplin" mode: the notebook where new notes go (the tree stays whole).
#[tauri::command]
fn set_notes_home(state: State<'_, AppState>, folder_id: String) -> Result<(), String> {
    if folder_id.is_empty() {
        return Err(E_NO_NOTEBOOK.into());
    }
    let mut cfg = state.config();
    cfg.root_folder_id = folder_id;
    state.save_config(cfg)
}

/// Shows every Joplin notebook; new notes keep going to the working notebook.
#[tauri::command]
fn set_whole_joplin(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut cfg = state.config();
    if cfg.root_folder_id.is_empty() {
        return Err(E_NO_NOTEBOOK.into());
    }
    cfg.whole_joplin = enabled;
    state.save_config(cfg)
}

// ---------------------------------------------------------------------------
// Notes & folders
// ---------------------------------------------------------------------------

#[tauri::command]
fn list_folders(state: State<'_, AppState>) -> Result<Vec<Folder>, String> {
    state.db().folders().map_err(err)
}

/// Notes of one folder, or of the whole Omanote tree when `folder_id` is empty.
#[tauri::command]
fn list_notes(state: State<'_, AppState>, folder_id: Option<String>) -> Result<Vec<NoteSummary>, String> {
    let ids = match folder_id.filter(|f| !f.is_empty()) {
        Some(f) => vec![f],
        None => state.root_tree()?,
    };
    state.db().notes_in(&ids).map_err(err)
}

#[tauri::command]
fn search_notes(state: State<'_, AppState>, query: String) -> Result<Vec<NoteSummary>, String> {
    let ids = state.root_tree()?;
    state.db().search_notes(&ids, &query).map_err(err)
}

#[tauri::command]
fn get_note(state: State<'_, AppState>, id: String) -> Result<Option<Note>, String> {
    state.db().note(&id).map_err(err)
}

#[tauri::command]
fn create_note(state: State<'_, AppState>, folder_id: Option<String>, text: String) -> Result<Note, String> {
    let parent = folder_id.filter(|f| !f.is_empty()).unwrap_or_else(|| state.config().root_folder_id);
    if parent.is_empty() {
        return Err(E_NO_NOTEBOOK.into());
    }
    state.db().create_note(&parent, &text).map_err(err)
}

#[tauri::command]
fn update_note(state: State<'_, AppState>, id: String, text: String) -> Result<Note, String> {
    state.db().update_note_text(&id, &text).map_err(err)
}

#[tauri::command]
fn move_note(state: State<'_, AppState>, id: String, folder_id: String) -> Result<(), String> {
    state.db().move_note(&id, &folder_id).map_err(err)
}

#[tauri::command]
fn promote_note(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.db().promote(&id).map_err(err)
}

#[tauri::command]
fn trash_note(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.db().trash(&id).map_err(err)
}

#[tauri::command]
fn create_folder(state: State<'_, AppState>, title: String, parent_id: Option<String>) -> Result<Folder, String> {
    // No parent: inside the working notebook. "" : a new top-level Joplin notebook.
    let parent = parent_id.unwrap_or_else(|| state.config().root_folder_id);
    state.db().create_folder(&title, &parent).map_err(err)
}

#[tauri::command]
fn rename_folder(state: State<'_, AppState>, id: String, title: String) -> Result<(), String> {
    state.db().update_folder(&id, Some(&title), None).map_err(err)
}

#[tauri::command]
fn move_folder(state: State<'_, AppState>, id: String, parent_id: String) -> Result<(), String> {
    state.db().update_folder(&id, None, Some(&parent_id)).map_err(err)
}

#[tauri::command]
fn trash_folder(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if id == state.config().root_folder_id {
        return Err(E_ROOT_NOTEBOOK.into());
    }
    let db = state.db();
    let tree = db.folder_subtree(&id).map_err(err)?;
    for note in db.notes_in(&tree).map_err(err)? {
        db.trash(&note.id).map_err(err)?;
    }
    for f in tree.iter().rev() {
        db.trash(f).map_err(err)?;
    }
    Ok(())
}

/// Path of this binary, which also runs the terminal and MCP commands
/// (`<path> mcp`): what AI agents are told to launch.
#[tauri::command]
fn cli_path() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "omanote".into())
}

#[tauri::command]
fn list_trash(state: State<'_, AppState>) -> Result<Vec<TrashItem>, String> {
    let cfg = state.config();
    if cfg.root_folder_id.is_empty() {
        return Ok(vec![]);
    }
    state.db().trashed(cfg.tree_root()).map_err(err)
}

#[tauri::command]
fn restore_item(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let cfg = state.config();
    state.db().restore(&id, &cfg.root_folder_id, cfg.tree_root()).map_err(err)
}

/// Deletes a trashed note or folder for good (also on the server at the next sync).
#[tauri::command]
fn purge_item(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.db().purge(&id).map_err(err)
}

#[tauri::command]
fn empty_trash(state: State<'_, AppState>) -> Result<usize, String> {
    let root = state.config().tree_root().to_string();
    state.db().empty_trash(&root).map_err(err)
}

// ---------------------------------------------------------------------------
// Timer
// ---------------------------------------------------------------------------

fn notification_text(lang: &str, event: &str, title: &str) -> String {
    let (done, work, rest) = match lang {
        "it" => ("Tempo scaduto", "Fine lavoro: pausa!", "Fine pausa: al lavoro!"),
        "es" => ("Se acabó el tiempo", "Fin del trabajo: ¡descanso!", "Fin del descanso: ¡a trabajar!"),
        "fr" => ("Temps écoulé", "Fin du travail : pause !", "Fin de la pause : au travail !"),
        "de" => ("Zeit abgelaufen", "Arbeitszeit vorbei: Pause!", "Pause vorbei: weiter geht's!"),
        "pt" => ("O tempo acabou", "Fim do trabalho: pausa!", "Fim da pausa: ao trabalho!"),
        "nl" => ("De tijd is om", "Werk klaar: pauze!", "Pauze voorbij: aan het werk!"),
        "pl" => ("Czas minął", "Koniec pracy: przerwa!", "Koniec przerwy: do pracy!"),
        _ => ("Time's up", "Work done: take a break!", "Break over: back to work!"),
    };
    let msg = match event {
        "work_done" => work,
        "rest_done" => rest,
        _ => done,
    };
    if title.is_empty() {
        msg.to_string()
    } else {
        format!("{title} — {msg}")
    }
}

fn emit_timer(app: &AppHandle, t: Option<&timer::Timer>) {
    let tick = t.map(|t| t.tick(now_ms()));
    #[cfg(desktop)]
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_title(tick.as_ref().map(|t| t.label.as_str()));
    }
    let _ = app.emit("timer", tick);
}

/// Runs a `timer …` line. Returns false if the line is not a timer command.
#[tauri::command]
fn timer_command(app: AppHandle, state: State<'_, AppState>, line: String) -> bool {
    let Some(cmd) = timer::parse(&line) else { return false };
    let now = now_ms();
    let mut slot = state.timer.lock().unwrap();
    match cmd {
        timer::Command::Pause => {
            if let Some(t) = slot.as_mut() {
                t.toggle_pause(now);
            }
        }
        timer::Command::Restart => {
            if let Some(t) = slot.as_mut() {
                t.restart(now);
            }
        }
        timer::Command::Stop => *slot = None,
        start => *slot = timer::Timer::start(&start, now),
    }
    emit_timer(&app, slot.as_ref());
    true
}

#[tauri::command]
fn timer_toggle(app: AppHandle, state: State<'_, AppState>) {
    let mut slot = state.timer.lock().unwrap();
    if let Some(t) = slot.as_mut() {
        t.toggle_pause(now_ms());
    }
    emit_timer(&app, slot.as_ref());
}

#[tauri::command]
fn timer_stop(app: AppHandle, state: State<'_, AppState>) {
    let mut slot = state.timer.lock().unwrap();
    *slot = None;
    emit_timer(&app, None);
}

#[tauri::command]
fn timer_state(state: State<'_, AppState>) -> Option<timer::Tick> {
    state.timer.lock().unwrap().as_ref().map(|t| t.tick(now_ms()))
}

fn spawn_timer_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let state = app.state::<AppState>();
            let (finished, snapshot) = {
                let mut slot = state.timer.lock().unwrap();
                let Some(t) = slot.as_mut() else { continue };
                if !t.running {
                    continue;
                }
                (t.advance(now_ms()), t.clone())
            };
            emit_timer(&app, Some(&snapshot));
            if let Some(event) = finished {
                use tauri_plugin_notification::NotificationExt;
                let lang = state.lang.lock().unwrap().clone();
                let _ = app
                    .notification()
                    .builder()
                    .title("Omanote")
                    .body(notification_text(&lang, event, &snapshot.title))
                    .sound("default")
                    .show();
                let _ = app.emit("timer-finished", event);
                if event == "done" {
                    // A finished countdown disappears after a short while.
                    let app2 = app.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(8)).await;
                        let st = app2.state::<AppState>();
                        let mut slot = st.timer.lock().unwrap();
                        if slot.as_ref().is_some_and(|t| !t.running && t.kind == timer::Kind::Countdown) {
                            *slot = None;
                            emit_timer(&app2, None);
                        }
                    });
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Images (Joplin resources)
// ---------------------------------------------------------------------------

fn image_mime(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// The bytes of a binary request body. Desktop and iOS send them raw; Android has no
/// custom-protocol IPC, so Tauri's postMessage fallback turns the `Uint8Array` into
/// a JSON array of numbers.
fn body_bytes(request: &tauri::ipc::Request<'_>) -> Option<Vec<u8>> {
    match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => Some(bytes.clone()),
        tauri::ipc::InvokeBody::Json(json) => serde_json::from_value(json.clone()).ok(),
    }
}

/// Stores a pasted image (raw request body; `x-name` / `x-mime` headers) as an
/// attachment and returns its id, to be referenced as `![name](:/id)`.
#[tauri::command]
fn add_image(state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let Some(bytes) = body_bytes(&request) else {
        return Err("expected raw image bytes".into());
    };
    let header = |k: &str| request.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let name = {
        let n = header("x-name");
        if n.is_empty() { "image.png".to_string() } else { n }
    };
    let mime = {
        let m = header("x-mime");
        if m.is_empty() { image_mime(&name).to_string() } else { m }
    };
    state.db().add_resource(&bytes, &mime, &name).map_err(err)
}

/// Replaces the file of an attachment (raw request body; `x-id` header): an edited
/// sketch keeps its id, so the notes showing it need no change.
#[tauri::command]
fn update_image(state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let Some(bytes) = body_bytes(&request) else {
        return Err("expected raw image bytes".into());
    };
    let id = request.headers().get("x-id").and_then(|v| v.to_str().ok()).unwrap_or("");
    state.db().update_resource(id, &bytes).map_err(err)
}

/// The bytes of an attachment, downloading it if needed. Sketches are read this way
/// (to show them and to reopen their strokes) so an edited one never comes from a
/// web view cache.
#[tauri::command]
async fn resource_bytes(state: State<'_, AppState>, id: String) -> Result<tauri::ipc::Response, String> {
    let Some(path) = resource_path(state, id).await? else {
        return Err("RESOURCE_MISSING".into());
    };
    std::fs::read(path).map(tauri::ipc::Response::new).map_err(err)
}


/// Local path of an attachment, downloading it from Joplin Server if needed.
#[tauri::command]
async fn resource_path(state: State<'_, AppState>, id: String) -> Result<Option<String>, String> {
    if let Some(p) = state.db().resource_file(&id).map_err(err)? {
        return Ok(Some(p.display().to_string()));
    }
    // Work on copies so a running sync is not blocked by (or blocking) the download.
    let (api, keys) = {
        let ctx = state.sync.lock().await;
        (ctx.api.clone(), ctx.keys.clone())
    };
    let Some(mut api) = api else { return Ok(None) };
    let mut keys = keys;
    let mut sync = Synchronizer {
        api: &mut api,
        store: &state.store,
        keys: &mut keys,
        client_id: state.config().client_id,
        client_type: CLIENT_TYPE,
    };
    match sync.fetch_resource(&id).await {
        Ok(path) => Ok(path.map(|p| p.display().to_string())),
        Err(e) => {
            log_errors(&state.dir, "resource", &[format!("{id}: {e}")]);
            Err(e.to_string())
        }
    }
}

// ---------------------------------------------------------------------------
// OCR
// ---------------------------------------------------------------------------

/// Text from an image sent as the raw request body (paste / drop in the UI).
#[tauri::command]
async fn ocr_image(request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let Some(bytes) = body_bytes(&request) else {
        return Err("OCR_FAILED|expected raw image bytes".into());
    };
    tauri::async_runtime::spawn_blocking(move || ocr::recognize(&bytes)).await.map_err(err)?
}


/// Select a region of the screen and return its text (desktop).
#[tauri::command]
async fn capture_text(app: AppHandle) -> Result<Option<String>, String> {
    #[cfg(desktop)]
    let window = app.get_webview_window("main");
    #[cfg(desktop)]
    if let Some(w) = &window {
        let _ = w.hide();
    }
    let res = tauri::async_runtime::spawn_blocking(|| {
        std::thread::sleep(Duration::from_millis(250));
        match ocr::capture_region()? {
            Some(png) => ocr::recognize(&png).map(Some),
            None => Ok(None),
        }
    })
    .await
    .map_err(err)?;
    #[cfg(desktop)]
    if let Some(w) = &window {
        let _ = w.show();
        let _ = w.set_focus();
    }
    let _ = &app;
    res
}

// ---------------------------------------------------------------------------
// Window (desktop): pin, hide, tray, global hotkey, single instance
// ---------------------------------------------------------------------------

#[tauri::command]
fn toggle_pin(window: tauri::WebviewWindow) -> Result<bool, String> {
    #[cfg(desktop)]
    {
        let pinned = !window.is_always_on_top().map_err(err)?;
        window.set_always_on_top(pinned).map_err(err)?;
        Ok(pinned)
    }
    #[cfg(mobile)]
    {
        let _ = window;
        Ok(false)
    }
}

/// macOS: shows or hides the traffic lights. Omanote has no title bar; the
/// window buttons appear together with the hover menu.
#[tauri::command]
fn set_window_controls(window: tauri::WebviewWindow, visible: bool) {
    #[cfg(target_os = "macos")]
    {
        let w = window.clone();
        let _ = window.run_on_main_thread(move || {
            use objc2_app_kit::{NSWindow, NSWindowButton};
            let Ok(ptr) = w.ns_window() else { return };
            // SAFETY: Tauri hands out the live NSWindow of this webview window,
            // and we are on the main thread as AppKit requires.
            let ns: &NSWindow = unsafe { &*(ptr as *const NSWindow) };
            for b in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
                if let Some(button) = ns.standardWindowButton(b) {
                    button.setHidden(!visible);
                }
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, visible);
}

#[tauri::command]
fn hide_window(window: tauri::WebviewWindow) {
    #[cfg(desktop)]
    let _ = window.hide();
    #[cfg(mobile)]
    let _ = window;
}

#[cfg(desktop)]
fn show_window(app: &AppHandle, quick_note: bool) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        if quick_note {
            let _ = app.emit("quick-note", ());
        }
    }
}

#[cfg(desktop)]
fn toggle_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) {
            let _ = w.hide();
        } else {
            show_window(app, false);
        }
    }
}

/// The id after `--open` (used by the Omarchy bar plugin to open a note).
fn open_arg(args: &[String]) -> Option<String> {
    let i = args.iter().position(|a| a == "--open")?;
    args.get(i + 1).filter(|id| !id.starts_with("--")).cloned()
}

/// Hands the UI the note asked for with `omanote --open <id>` at launch.
#[tauri::command]
fn take_launch_note(state: State<'_, AppState>) -> Option<String> {
    state.launch_note.lock().unwrap().take()
}

/// `omanote --toggle` (Hyprland binding on Omarchy), `--new`, `--capture`, `--open <id>`.
#[cfg(desktop)]
fn handle_args(app: &AppHandle, args: &[String]) {
    if let Some(id) = open_arg(args) {
        show_window(app, false);
        let _ = app.emit("open-note", id);
    } else if args.iter().any(|a| a == "--toggle") {
        toggle_window(app);
    } else if args.iter().any(|a| a == "--new") {
        show_window(app, true);
    } else if args.iter().any(|a| a == "--capture") {
        show_window(app, false);
        let _ = app.emit("capture-text", ());
    } else {
        show_window(app, false);
    }
}

/// True when the Omanote widget for the Omarchy bar is installed.
#[cfg(desktop)]
fn omarchy_bar_plugin_installed() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".config/omarchy/plugins/tinyworkshop.omanote/manifest.json").is_file())
            .unwrap_or(false)
}

#[cfg(desktop)]
fn setup_desktop(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let new_note = MenuItem::with_id(app, "new", "+  Omanote", true, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Omanote", true, None::<&str>)?;
    let capture = MenuItem::with_id(app, "capture", "⌖  OCR", true, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "⟳  Sync", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "⏻  Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&new_note, &show, &capture, &sync, &sep, &quit])?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Omanote")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "new" => show_window(app, true),
            "show" => show_window(app, false),
            "capture" => {
                show_window(app, false);
                let _ = app.emit("capture-text", ());
            }
            "sync" => spawn_sync(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                toggle_window(tray.app_handle());
            }
        });
    // Monochrome pencil. On macOS it is a template image: the system tints it
    // white or black to match the menu bar, like its own icons.
    tray = tray.icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?);
    #[cfg(target_os = "macos")]
    {
        tray = tray.icon_as_template(true);
    }
    // On Omarchy the bar plugin (omarchy-plugin/) is the app's bar icon: a tray
    // icon as well would show Omanote twice.
    if !omarchy_bar_plugin_installed() {
        tray.build(app)?;
    }

    // Wayland (Omarchy) does not let apps grab global keys: there the hotkey
    // is a Hyprland binding running `omanote --toggle` (see Settings).
    let hotkey = app.state::<AppState>().config().hotkey;
    app.handle().plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, _shortcut, event| {
                if event.state() == ShortcutState::Pressed {
                    toggle_window(app);
                }
            })
            .build(),
    )?;
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        if let Err(e) = app.global_shortcut().register(hotkey.as_str()) {
            log::warn!("cannot register global shortcut {hotkey}: {e}");
        }
    }
    Ok(())
}

/// Other processes (CLI, MCP server, AI agents) write to the same database:
/// refresh the UI when they do.
fn spawn_external_change_watch(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last = app.state::<AppState>().db().data_version().unwrap_or(0);
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let v = app.state::<AppState>().db().data_version().unwrap_or(last);
            if v != last {
                last = v;
                let _ = app.emit("data-changed", ());
            }
        }
    });
}

/// Debug builds only: JS errors and diagnostics from the webview end up in the
/// `tauri dev` log, and `<data dir>/debug-eval.js` (if present) is run in the
/// window, then deleted. Lets tooling inspect the real WKWebView/WebKitGTK.
#[cfg(debug_assertions)]
#[tauri::command]
fn debug_log(msg: String) {
    eprintln!("[webview] {msg}");
}

#[cfg(debug_assertions)]
fn spawn_debug_eval(app: AppHandle) {
    let path = app.state::<AppState>().dir.join("debug-eval.js");
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if let Ok(js) = std::fs::read_to_string(&path) {
                let _ = std::fs::remove_file(&path);
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.eval(&js);
                }
            }
        }
    });
}

/// The ECB reference rates for the calculator, EUR based: the table cached next
/// to the database, downloaded at most once a day. `error` says why a stale
/// table is being used (offline, server down); the UI keeps working with it, and
/// with the "1 € = 1.08 $" lines a note can declare.
#[tauri::command]
async fn fx_rates(state: tauri::State<'_, AppState>) -> Result<serde_json::Value, String> {
    let dir = state.dir.clone();
    let (table, error) = omanote_core::fx::rates(&dir, now_ms() / 1000).await;
    let (date, fetched_at, rates) = match table {
        Some(t) => (t.date, t.fetched_at, t.rates),
        None => (String::new(), 0, Default::default()),
    };
    Ok(serde_json::json!({
        "base": "EUR",
        "date": date,
        "fetched_at": fetched_at,
        "rates": rates,
        "error": error,
    }))
}

/// The palette Omanote should use: `Some` only on Omarchy systems.
#[tauri::command]
fn get_system_theme() -> Option<theme::OmarchyTheme> {
    theme::current()
}

// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();

    // Must be the first plugin: a second launch forwards its args and exits.
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            handle_args(app, &args);
        }));
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    #[cfg(target_os = "android")]
    {
        builder = builder.plugin(ocr::android_plugin());
    }

    let app = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_pencil::init())
        .setup(|app| {
            #[cfg(target_os = "android")]
            android_tls::init();
            let dir = app.path().app_data_dir()?;
            // Owner-only (0700), also tightening the folder of an older install.
            omanote_core::private_fs::create_dir(&dir)?;
            let store = Store::open(dir.join(omanote_core::config::DB_FILE)).map_err(|e| e.to_string())?;
            let config = Config::load(&dir);
            #[cfg(target_os = "ios")]
            let _ = TABLET.set(detect_ipad());
            let interval = config.sync_interval_secs.max(30);
            app.manage(AppState {
                dir,
                store: Arc::new(Mutex::new(store)),
                config: Mutex::new(config),
                sync: tokio::sync::Mutex::new(SyncCtx::default()),
                e2ee_state: Mutex::new((false, false)),
                timer: Mutex::new(None),
                lang: Mutex::new("en".into()),
                launch_note: Mutex::new(open_arg(&std::env::args().collect::<Vec<_>>())),
            });

            #[cfg(desktop)]
            setup_desktop(app)?;

            // No title bar: macOS keeps the traffic lights (hidden until the hover
            // menu shows), Linux drops the decorations (Hyprland has none anyway).
            if let Some(w) = app.get_webview_window("main") {
                #[cfg(target_os = "linux")]
                let _ = w.set_decorations(false);
                set_window_controls(w, false);
            }

            // Follow the Omarchy theme while the app runs.
            if let Some(initial) = theme::current() {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let mut last = initial;
                    loop {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        if let Some(t) = theme::current() {
                            if t != last {
                                last = t.clone();
                                let _ = handle.emit("theme-changed", t);
                            }
                        }
                    }
                });
            }

            spawn_timer_loop(app.handle().clone());
            #[cfg(debug_assertions)]
            spawn_debug_eval(app.handle().clone());
            spawn_external_change_watch(app.handle().clone());

            // Periodic background sync.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let _ = run_sync(&handle, false, true).await;
                    tokio::time::sleep(Duration::from_secs(interval)).await;
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Desktop: closing the window keeps Omanote in the menu bar / tray.
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
            #[cfg(mobile)]
            let _ = (window, event);
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            get_system_theme,
            take_launch_note,
            set_language,
            setup,
            use_local,
            unlock,
            logout,
            sync_now,
            resync_all,
            set_root_folder,
            set_whole_joplin,
            set_notes_home,
            list_folders,
            list_notes,
            search_notes,
            get_note,
            create_note,
            update_note,
            move_note,
            promote_note,
            trash_note,
            create_folder,
            rename_folder,
            move_folder,
            trash_folder,
            list_trash,
            cli_path,
            restore_item,
            purge_item,
            empty_trash,
            reupload_local,
            accept_e2ee_off,
            timer_command,
            timer_toggle,
            timer_stop,
            timer_state,
            ocr_image,
            add_image,
            update_image,
            resource_path,
            resource_bytes,
            capture_text,
            toggle_pin,
            fx_rates,
            hide_window,
            set_window_controls,
            #[cfg(desktop)]
            update::check_update,
            #[cfg(desktop)]
            update::install_update,
            #[cfg(debug_assertions)]
            debug_log,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Omanote");

    app.run(|_app, _event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = _event {
            show_window(_app, false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{any_dir, open_arg};
    use std::path::PathBuf;

    #[test]
    fn finds_omarchy_in_any_of_its_homes() {
        let here = std::env::temp_dir();
        let missing = here.join("omanote-no-such-omarchy-dir");
        assert!(any_dir([None, Some(missing.clone()), Some(here.clone())])); // e.g. /usr/share/omarchy
        assert!(any_dir([Some(here), None, None])); // $OMARCHY_PATH
        assert!(!any_dir([None, Some(missing), None]));
        assert!(!any_dir([None, Some(PathBuf::from("/etc/hostname")), None])); // a file is not it
    }

    #[test]
    fn reads_open_arg() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(open_arg(&a(&["omanote", "--open", "abc123"])).as_deref(), Some("abc123"));
        assert_eq!(open_arg(&a(&["omanote", "--open"])), None);
        assert_eq!(open_arg(&a(&["omanote", "--open", "--toggle"])), None);
        assert_eq!(open_arg(&a(&["omanote", "--toggle"])), None);
    }
}
