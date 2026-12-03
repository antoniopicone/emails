pub mod actions;
pub mod autostart;
pub mod blocked;
pub mod db;
pub mod drafts;
pub mod error;
pub mod imap;
pub mod logos;
pub mod model;
pub mod oauth;
pub mod parse;
pub mod rules;
#[cfg(test)]
mod sample_data;
pub mod search;
pub mod smtp;
pub mod status;
pub mod store;
pub mod sync;
mod webview;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

use db::Db;
use error::{Error, Result};
use imap::Session;
use model::*;
use tauri_plugin_notification::NotificationExt;

const KEYRING_SERVICE: &str = "emails";

static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Note the moment the program started, for the start-up timing below. Called first thing in `main`.
pub fn mark_start() {
    let _ = STARTED.set(std::time::Instant::now());
}

/// True from start until the window is first shown, when it was not started hidden in the tray.
static SHOW_WHEN_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How long the window waits for the interface before it is shown anyway, empty or not.
const SHOW_AT_THE_LATEST: std::time::Duration = std::time::Duration::from_secs(10);

/// Show the window the first time it is due, and never again from here.
fn show_window_once(app: &AppHandle) {
    if SHOW_WHEN_READY.swap(false, std::sync::atomic::Ordering::Relaxed) {
        show_window(app);
    }
}

/// The interface calls this as soon as its first screen is in the page, so the window
/// never appears empty while the interface loads. It cannot wait for a drawn frame: a
/// hidden web view draws none.
#[tauri::command]
fn interface_ready(app: AppHandle) {
    if let (Some(_), Some(started)) = (std::env::var_os("EMAILS_TIMING"), STARTED.get()) {
        eprintln!("emails-interface-ms {}", started.elapsed().as_millis());
    }
    show_window_once(&app);
}

/// The interface calls this once, right after it has drawn the first message list.
/// With `EMAILS_TIMING` set it prints how long start-up took; `EMAILS_TIMING=exit`
/// also quits, so a script can measure many starts in a row. Otherwise it does nothing.
#[tauri::command]
fn mark_ready(app: AppHandle) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(mode) = std::env::var_os("EMAILS_TIMING") else { return };
    if let Some(started) = STARTED.get() {
        eprintln!("emails-ready-ms {}", started.elapsed().as_millis());
    }
    if mode == "exit" {
        app.exit(0);
    }
}

// What the app stored under its earlier name is adopted on first start.
const OLD_KEYRING_SERVICE: &str = "OpenWren";
const OLD_DATA_DIR: &str = "org.openwren.app";
const OLD_DATABASE: &str = "openwren.db";
const DATABASE: &str = "emails.db";

/// Move the data folder of the app's earlier name into place, database included.
fn adopt_old_data(dir: &std::path::Path) {
    let Some(old) = dir.parent().map(|parent| parent.join(OLD_DATA_DIR)) else { return };
    if dir.join(DATABASE).exists() || !old.join(OLD_DATABASE).exists() {
        return;
    }
    // The new folder may already exist, empty or with nothing but web view files.
    let _ = std::fs::remove_dir_all(dir);
    if std::fs::rename(&old, dir).is_err() {
        return;
    }
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::rename(dir.join(format!("{OLD_DATABASE}{suffix}")), dir.join(format!("{DATABASE}{suffix}")));
    }
}

/// Move one keyring entry from the app's earlier name to the current one.
fn adopt_old_secret(user: &str) {
    let (Ok(new), Ok(old)) = (keyring::Entry::new(KEYRING_SERVICE, user), keyring::Entry::new(OLD_KEYRING_SERVICE, user)) else { return };
    if !matches!(new.get_password(), Err(keyring::Error::NoEntry)) {
        return;
    }
    if let Ok(secret) = old.get_password() {
        // The old entry goes only once the new one reads back: it may hold the database's key.
        if new.set_password(&secret).is_ok() && new.get_password().is_ok_and(|saved| saved == secret) {
            let _ = old.delete_credential();
        }
    }
}
/// Bodies downloaded between two header syncs, so new mail is never far behind.
const BODIES_PER_ROUND: u32 = 400;
/// Sender checks re-read between two header syncs.
const HEADER_INFO_PER_ROUND: u32 = 4000;
const RETRY_AFTER: Duration = Duration::from_secs(30);
const IDLE_FOR: Duration = Duration::from_secs(20 * 60);
const POLL_EVERY: Duration = Duration::from_secs(120);

pub struct AppState {
    db: Db,
    /// A read-only connection for what the interface shows, so lists and searches never
    /// wait behind the background sync's writes (see `store::open_reader`).
    reader: Db,
    /// One spare connection per account for things the user is waiting on
    /// (opening a message, changing a flag). Background sync has its own.
    interactive: tokio::sync::Mutex<HashMap<i64, Session>>,
    /// Wakes an account's background task out of its idle wait.
    wakers: Mutex<HashMap<i64, Arc<Notify>>>,
    /// Wakes the outbox worker when something is queued.
    outbox_wake: Notify,
    /// True once the tray icon exists, so the window may hide there instead of quitting.
    tray: std::sync::atomic::AtomicBool,
    /// A newer version, once the daily check has found one.
    /// OAuth access tokens per account, with their expiry (Unix seconds).
    tokens: Mutex<HashMap<i64, (String, i64)>>,
    /// Held while a renewed sign-in token is saved, and while an account and its token are
    /// deleted, so that a renewal cannot put back the token of an account removed meanwhile.
    credentials: tokio::sync::Mutex<()>,
}

// ---------- passwords ----------

async fn save_password(address: String, password: String) -> Result<()> {
    tokio::task::spawn_blocking(move || -> Result<()> {
        keyring::Entry::new(KEYRING_SERVICE, &address)?.set_password(&password)?;
        Ok(())
    })
    .await?
    .map_err(|e| Error(format!("Could not save the password in the system keyring: {}", e.0)))
}

async fn load_password(address: String) -> Result<String> {
    tokio::task::spawn_blocking(move || -> Result<String> { Ok(keyring::Entry::new(KEYRING_SERVICE, &address)?.get_password()?) })
        .await?
        .map_err(|e| Error(format!("Could not read the password from the system keyring: {}", e.0)))
}

async fn forget_password(address: String) {
    let _ = tokio::task::spawn_blocking(move || keyring::Entry::new(KEYRING_SERVICE, &address).and_then(|e| e.delete_credential())).await;
}

/// True when the name Microsoft signed the user in with shows that the mailbox is not the
/// one at the typed address. Microsoft reports the account's main name, never the alias that
/// was typed, so the two differ honestly in one case: an account whose main name is an address
/// from elsewhere (say Gmail), with its Outlook address as an alias. An account whose main
/// name is itself an Outlook address has its mailbox there.
fn other_mailbox(typed: &str, signed_in: &str) -> bool {
    let domain = |address: &str| address.rsplit('@').next().unwrap_or("").to_lowercase();
    let microsoft = |domain: &str| {
        let labels: Vec<&str> = domain.split('.').collect();
        let country = |l: &str| l.len() == 2 && l.bytes().all(|b| b.is_ascii_lowercase());
        domain == "msn.com"
            || matches!(labels.as_slice(), [name, rest @ ..] if ["outlook", "hotmail", "live"].contains(name)
                && match rest { [one] => *one == "com" || country(one), [a, b] => ["com", "co"].contains(a) && country(b), _ => false })
    };
    !typed.eq_ignore_ascii_case(signed_in) && (microsoft(&domain(signed_in)) || !microsoft(&domain(typed)))
}

/// The key of the encrypted database, kept in the system keyring.
/// Made on first use; never recreated when a database already depends on it.
pub fn database_key(database: &std::path::Path) -> std::result::Result<String, String> {
    let keyring_error = |e: keyring::Error| format!("emails could not use the system keyring, which holds the key of its mail database: {e}");
    adopt_old_secret("database-key");
    let entry = keyring::Entry::new(KEYRING_SERVICE, "database-key").map_err(keyring_error)?;
    match entry.get_password() {
        Ok(key) => Ok(key),
        Err(keyring::Error::NoEntry) if database.exists() && !store::is_plain(database) => Err(format!(
            "The key for the mail database is missing from the system keyring. To start again with an empty app, delete {}.",
            database.display()
        )),
        Err(keyring::Error::NoEntry) => {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).map_err(|e| format!("No random numbers available: {e}"))?;
            let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            entry.set_password(&key).map_err(keyring_error)?;
            Ok(key)
        }
        Err(e) => Err(keyring_error(e)),
    }
}

/// A client ID built into official packages. Other builds have none, and the user enters their own.
fn built_in(value: Option<&'static str>) -> Option<String> {
    value.map(str::trim).filter(|v| !v.is_empty()).map(String::from)
}

/// What emails signs in to a provider with: a client ID stored by an earlier version, or else the built-in one.
fn oauth_config(db: &Db, provider: Provider) -> Result<oauth::Config> {
    let conn = db::lock(db);
    let setting = |key: &str| -> Result<Option<String>> { Ok(db::get_setting(&conn, key)?.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())) };
    match provider {
        Provider::Google => {
            let (id, secret) = match setting("google_client_id")? {
                Some(id) => (id, setting("google_client_secret")?.unwrap_or_default()),
                None => (
                    built_in(option_env!("EMAILS_GOOGLE_CLIENT_ID")).ok_or(Error("This copy of emails was built without a Google client ID. Use an app password instead.".into()))?,
                    built_in(option_env!("EMAILS_GOOGLE_CLIENT_SECRET")).unwrap_or_default(),
                ),
            };
            Ok(oauth::Config::google(id, secret))
        }
        Provider::Microsoft => {
            let id = setting("microsoft_client_id")?
                .or_else(|| built_in(option_env!("EMAILS_MICROSOFT_CLIENT_ID")))
                .ok_or(Error("This copy of emails was built without a Microsoft client ID (EMAILS_MICROSOFT_CLIENT_ID).".into()))?;
            Ok(oauth::Config::microsoft(id))
        }
    }
}

/// The providers whose browser sign-in can be used right now.
#[tauri::command]
fn sign_in_providers(state: State<'_, AppState>) -> Vec<Provider> {
    [Provider::Google, Provider::Microsoft].into_iter().filter(|p| oauth_config(&state.db, *p).is_ok()).collect()
}

/// The account's address, settings and a secret that works right now:
/// its password, or a fresh access token.
async fn account_secret(state: &AppState, account_id: i64) -> Result<(String, AccountSettings, Secret)> {
    let (address, settings) = db::account_settings(&db::lock(&state.db), account_id)?;
    let stored = load_password(address.clone()).await?;
    let Some(provider) = settings.provider() else {
        return Ok((address, settings, Secret::Password(stored)));
    };
    if let Some((token, expires)) = state.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&account_id).cloned() {
        if expires > now() + 60 {
            return Ok((address, settings, Secret::OAuthToken(token)));
        }
    }
    // For these accounts the keyring holds the refresh token.
    let tokens = oauth::refresh(&oauth_config(&state.db, provider)?, &stored).await?;
    // Microsoft replaces the refresh token each time it is used. Keep the new one.
    if let Some(next) = tokens.refresh_token.filter(|next| *next != stored) {
        // The account may have been removed while the provider was answering. Its token
        // must not come back into the keyring then: removal waits for this lock too.
        let _saving = state.credentials.lock().await;
        if db::account_settings(&db::lock(&state.db), account_id).is_err() {
            return Err(Error("This account was removed.".into()));
        }
        save_password(address.clone(), next).await?;
    }
    state.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(account_id, (tokens.access_token.clone(), now() + tokens.expires_in));
    Ok((address, settings, Secret::OAuthToken(tokens.access_token)))
}

async fn connect_account(state: &AppState, account_id: i64) -> Result<Session> {
    let (_, settings, secret) = account_secret(state, account_id).await?;
    let imap = settings.imap.ok_or(Error("This account has no IMAP server.".into()))?;
    imap::connect_with(&imap, &secret).await
}

/// Borrow the account's interactive connection, opening one if needed.
async fn take_session(state: &AppState, account_id: i64) -> Result<Session> {
    if let Some(session) = state.interactive.lock().await.remove(&account_id) {
        return Ok(session);
    }
    connect_account(state, account_id).await
}

async fn return_session(state: &AppState, account_id: i64, session: Session) {
    state.interactive.lock().await.insert(account_id, session);
}

// ---------- background sync ----------

struct UiNotifier(AppHandle);

impl sync::Notifier for UiNotifier {
    fn progress(&self, progress: Progress) {
        let _ = self.0.emit("sync-progress", progress);
    }
    fn changed(&self, account_id: i64) {
        let _ = self.0.emit("mail-changed", account_id);
    }
    fn new_mail(&self, _account_id: i64, mail: &[(String, String)]) {
        let state = self.0.state::<AppState>();
        if db::get_setting(&db::lock(&state.db), "notifications").ok().flatten().as_deref() == Some("off") {
            return;
        }
        let (title, body) = match mail {
            [(from, subject)] => (notification_text(from, 120), notification_text(subject, 200)),
            many => (format!("{} new messages", many.len()), notification_text(&many.iter().take(3).map(|m| m.0.as_str()).collect::<Vec<_>>().join(", "), 300)),
        };
        let _ = self.0.notification().builder().title(title).body(body).show();
    }
}

/// Wait for the server to announce a change in the inbox, a wake-up, or a timeout.
async fn wait_for_news(mut session: Session, wake: &Notify) -> Result<Session> {
    if !session.capabilities().await?.has_str("IDLE") {
        tokio::select! { _ = tokio::time::sleep(POLL_EVERY) => {}, _ = wake.notified() => {} }
        return Ok(session);
    }
    session.select("INBOX").await?;
    let mut handle = session.idle();
    handle.init().await?;
    {
        let (wait, stop) = handle.wait_with_timeout(IDLE_FOR);
        tokio::select! { result = wait => { result?; }, _ = wake.notified() => {} }
        drop(stop);
    }
    Ok(handle.done().await?)
}

/// One connection's worth of syncing. Returns only on error.
async fn sync_loop(app: &AppHandle, account_id: i64, wake: &Notify) -> Result<()> {
    let state = app.state::<AppState>();
    let notifier = UiNotifier(app.clone());
    let mut session = connect_account(&state, account_id).await?;
    loop {
        sync::run_ops(&state.db, &mut session, account_id).await?;
        sync::sync_headers(&state.db, &mut session, account_id, &notifier).await?;
        // Sender checks of mail synced by an earlier version come before message text:
        // they are small, and logos and warnings depend on them. Newest mail first.
        let unread_headers = sync::sync_header_info(&state.db, &mut session, account_id, HEADER_INFO_PER_ROUND).await?;
        // Which server's sender checks to believe is learned from the mailbox as a whole.
        if db::learn_auth_server(&db::lock(&state.db), account_id)? || unread_headers > 0 {
            sync::Notifier::changed(&notifier, account_id);
        }
        // "Keep message text for": 0 means everything, otherwise a number of days.
        let days: i64 = db::get_setting(&db::lock(&state.db), "body_days")?.and_then(|v| v.parse().ok()).unwrap_or(0);
        let not_older_than = if days > 0 { now() - days * 86_400 } else { 0 };
        let left = sync::sync_bodies(&state.db, &mut session, account_id, BODIES_PER_ROUND, not_older_than, &notifier).await?;
        if left > 0 || unread_headers > 0 {
            continue;
        }
        sync::Notifier::progress(&notifier, Progress { account_id, phase: "idle".into(), done: 0, total: 0, message: String::new() });
        session = wait_for_news(session, wake).await?;
    }
}

fn spawn_account(app: AppHandle, account_id: i64) {
    let wake = Arc::new(Notify::new());
    app.state::<AppState>().wakers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(account_id, wake.clone());
    tauri::async_runtime::spawn(async move {
        loop {
            if !db::account_exists(&db::lock(&app.state::<AppState>().db), account_id).unwrap_or(false) {
                return; // the account was removed
            }
            if let Err(e) = sync_loop(&app, account_id, &wake).await {
                let _ = app.emit("sync-progress", Progress { account_id, phase: "error".into(), done: 0, total: 0, message: e.0 });
            }
            tokio::select! { _ = tokio::time::sleep(RETRY_AFTER) => {}, _ = wake.notified() => {} }
        }
    });
}

// ---------- commands ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    schema_version: i64,
    /// Where the mail database is kept.
    data_dir: String,
    /// The SQLCipher version encrypting the database.
    cipher: String,
    /// The font this desktop is set to use ("Segoe UI"), or empty when it cannot be read.
    system_font: String,
    /// True when the desktop uses the light weight of that font.
    system_font_light: bool,
}

/// The desktop's interface font, from the GNOME setting (also honoured by most GTK desktops).
/// The setting reads like "Segoe UI Light 11": family, optional style words, size.
fn desktop_font() -> (String, bool) {
    // Asked once per run: starting a program on every call costs more than the answer is worth.
    static FONT: std::sync::OnceLock<(String, bool)> = std::sync::OnceLock::new();
    FONT.get_or_init(read_desktop_font).clone()
}

fn read_desktop_font() -> (String, bool) {
    let setting = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "font-name"])
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string())
        .unwrap_or_default();
    parse_desktop_font(&setting)
}

fn parse_desktop_font(setting: &str) -> (String, bool) {
    const STYLES: &[&str] = &["thin", "extra-light", "ultra-light", "light", "semi-light", "book", "regular", "normal", "medium", "semi-bold", "demi-bold", "bold", "extra-bold", "ultra-bold", "black", "heavy", "italic", "oblique", "condensed", "semi-condensed", "expanded"];
    let mut words: Vec<&str> = setting.split_whitespace().collect();
    if words.last().is_some_and(|w| w.parse::<f32>().is_ok()) {
        words.pop();
    }
    let mut light = false;
    while let Some(last) = words.last().map(|w| w.to_lowercase()) {
        if !STYLES.contains(&last.as_str()) || words.len() == 1 {
            break;
        }
        light |= last.contains("light") || last == "thin";
        words.pop();
    }
    // Only letters, digits, spaces and hyphens: the name is put into a style rule.
    let family: String = words.join(" ").chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect();
    (family, light)
}

#[tauri::command]
fn app_info(app: AppHandle, state: State<'_, AppState>) -> Result<AppInfo> {
    let (system_font, system_font_light) = desktop_font();
    let conn = db::lock(&state.db);
    Ok(AppInfo {
        version: app.package_info().version.to_string(),
        schema_version: store::schema_version(&conn)?,
        data_dir: app.path().app_data_dir().map(|d| d.display().to_string()).unwrap_or_default(),
        cipher: conn.query_row("PRAGMA cipher_version", [], |r| r.get(0)).unwrap_or_default(),
        system_font,
        system_font_light,
    })
}

#[tauri::command]
fn list_accounts(state: State<'_, AppState>) -> Result<Vec<Account>> {
    db::list_accounts(&db::lock(&state.reader))
}

/// Put the accounts in the order the user chose; the sidebar and Settings list them so.
#[tauri::command]
fn reorder_accounts(state: State<'_, AppState>, ids: Vec<i64>) -> Result<()> {
    db::reorder_accounts(&mut db::lock(&state.db), &ids)
}

/// Edit an account's sender name and its sidebar label.
#[tauri::command]
fn update_account(app: AppHandle, state: State<'_, AppState>, id: i64, display_name: String, label: String) -> Result<()> {
    if label.chars().count() > 40 || display_name.chars().count() > 100 {
        return Err(Error("That name is too long.".into()));
    }
    db::update_account(&db::lock(&state.db), id, &display_name, &label)?;
    let _ = app.emit("mail-changed", id);
    Ok(())
}

// Reading commands are `async` so they run off the thread that draws the window: a
// synchronous command freezes it for as long as the database takes.
#[tauri::command]
async fn list_folders(state: State<'_, AppState>) -> Result<Vec<Folder>> {
    db::list_folders(&db::lock(&state.reader))
}

/// Mark every message of a folder as read; -1 means the inboxes of all accounts.
#[tauri::command]
fn mark_folder_read(app: AppHandle, state: State<'_, AppState>, folder_id: i64) -> Result<()> {
    let accounts = db::mark_folder_read(&db::lock(&state.db), folder_id)?;
    for account in accounts {
        wake_account(&state, account);
    }
    let _ = app.emit("mail-changed", 0);
    Ok(())
}

/// Block the sender of a message (or everyone at their domain): their inbox mail
/// moves to Junk now, and new mail from them goes there as it arrives.
/// Returns ids that `undo_moves` accepts for a few seconds (for the moves, not the block).
#[tauri::command]
fn block_sender(app: AppHandle, state: State<'_, AppState>, id: i64, whole_domain: bool) -> Result<Vec<i64>> {
    let ids = {
        let conn = db::lock(&state.db);
        let address: String = conn.query_row("SELECT from_address FROM messages WHERE id = ?1", [id], |r| r.get(0))?;
        let entry = blocked::entry_for(&address, whole_domain).ok_or(Error("This message has no sender address to block.".into()))?;
        let mut entries = blocked::list(&conn)?;
        if !entries.contains(&entry) {
            entries.push(entry.clone());
            blocked::save(&conn, &entries)?;
        }
        blocked::inbox_messages(&conn, &entry)?
    };
    let accounts = accounts_of(&state.db, &ids);
    let mut ops = Vec::new();
    for id in &ids {
        // An account without a Junk folder keeps the message where it is.
        ops.extend(actions::move_to_role(&state.db, *id, "junk", now()).ok().flatten());
    }
    let _ = app.emit("mail-changed", 0);
    wake_later(&app, accounts, Duration::from_secs(actions::UNDO_WINDOW as u64 + 1));
    Ok(ops)
}

/// Show a folder under Favorites, or stop showing it there.
#[tauri::command]
fn set_favorite(app: AppHandle, state: State<'_, AppState>, folder_id: i64, favorite: bool) -> Result<()> {
    db::set_favorite(&db::lock(&state.db), folder_id, favorite)?;
    let _ = app.emit("mail-changed", 0);
    Ok(())
}

/// How long after the last change a draft is uploaded to the server.
const DRAFT_UPLOAD_AFTER: i64 = 5;

fn wake_account(state: &AppState, account_id: i64) {
    if let Some(wake) = state.wakers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&account_id) {
        wake.notify_one();
    }
}

/// Save a draft here at once, and on the server shortly after.
/// `message_id` is given when the draft continues one that is already on the server.
#[tauri::command]
fn save_draft(app: AppHandle, state: State<'_, AppState>, id: Option<i64>, account_id: i64, content: String, message_id: Option<String>) -> Result<i64> {
    let conn = db::lock(&state.db);
    let message_id = match message_id.filter(|m| !m.trim().is_empty()) {
        Some(existing) => existing.trim_matches(['<', '>']).to_string(),
        None => {
            let (address, _, _) = db::account_identity(&conn, account_id)?;
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(|e| Error(format!("No random numbers available: {e}")))?;
            format!("{}@{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>(), address.rsplit('@').next().unwrap_or("emails.local"))
        }
    };
    let saved = db::save_draft(&conn, id, account_id, &content, &message_id, now())?;
    db::queue_draft_upload(&conn, account_id, saved, now() + DRAFT_UPLOAD_AFTER)?;
    wake_later(&app, vec![account_id], Duration::from_secs(DRAFT_UPLOAD_AFTER as u64 + 1));
    Ok(saved)
}

#[tauri::command]
fn list_drafts(state: State<'_, AppState>) -> Result<Vec<LocalDraft>> {
    db::list_drafts(&db::lock(&state.reader))
}

/// Delete a draft here and on the server (when it is sent or discarded).
#[tauri::command]
fn delete_draft(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<()> {
    if let Some(account_id) = db::delete_draft(&db::lock(&state.db), id)? {
        wake_account(&state, account_id);
        let _ = app.emit("mail-changed", account_id);
    }
    Ok(())
}

/// True for an address on the public internet: not this computer, not a home or office network.
fn is_public(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    let v4_public = |a: std::net::Ipv4Addr| {
        let [first, second, ..] = a.octets();
        !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || a.is_documentation())
            && first != 0
            && first < 240 // reserved
            && !(first == 100 && (64..128).contains(&second)) // shared address space used by internet providers
            && !(first == 198 && (18..20).contains(&second)) // network benchmarking
            && !(first == 192 && second == 0 && a.octets()[2] == 0) // protocol assignments
    };
    match ip {
        IpAddr::V4(a) => v4_public(a),
        IpAddr::V6(a) => {
            let s = a.segments();
            let embedded = |high: u16, low: u16| std::net::Ipv4Addr::from((u32::from(high) << 16) | u32::from(low));
            if let Some(mapped) = a.to_ipv4_mapped() {
                v4_public(mapped)
            } else if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
                v4_public(embedded(s[6], s[7])) // NAT64: an IPv4 address in an IPv6 one
            } else if s[0] == 0x2002 {
                v4_public(embedded(s[1], s[2])) // 6to4
            } else {
                !(a.is_loopback()
                    || a.is_unspecified()
                    || a.is_multicast()
                    || (s[0] & 0xfe00) == 0xfc00
                    || (s[0] & 0xffc0) == 0xfe80
                    || (s[0] == 0x2001 && s[1] == 0) // Teredo tunnels
                    || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                    || (s[0] == 0x64 && s[1] == 0xff9b)) // local NAT64
            }
        }
    }
}

/// What an unsubscribe-by-mail request may contain: (recipient, subject, text).
///
/// The `mailto:` address comes from the message, so its author must not be able to
/// write a mail in the reader's name: exactly one plain address, no further
/// recipients, and a short one-line subject and text.
fn unsubscribe_mail(mailto: &str) -> Option<(String, String, String)> {
    let target = reqwest::Url::parse(mailto).ok().filter(|u| u.scheme() == "mailto")?;
    let to = target.path();
    let (local, domain) = to.split_once('@')?;
    let plain = |part: &str, extra: &str| !part.is_empty() && part.len() <= 128 && part.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    if !plain(local, "._+-=") || !plain(domain, ".-") || !domain.contains('.') {
        return None;
    }
    let mut subject = None;
    let mut body = None;
    for (key, value) in target.query_pairs() {
        match key.to_ascii_lowercase().as_str() {
            "subject" => subject = Some(value.into_owned()),
            "body" => body = Some(value.into_owned()),
            // to, cc, bcc or any other header: not something an unsubscribe request needs.
            _ => return None,
        }
    }
    let short = |text: Option<String>, max: usize| {
        let line: String = text.unwrap_or_default().chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect();
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() { "unsubscribe".to_string() } else { line }
    };
    Some((to.to_string(), short(subject, 120), short(body, 200)))
}

/// Ask a mailing's sender to stop writing. Returns what was done:
/// "posted" (request sent directly), "mailed" (unsubscribe mail queued) or "opened" (web page opened).
#[tauri::command]
async fn unsubscribe(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<String> {
    use tauri_plugin_opener::OpenerExt;
    let (account_id, confirmed, options) = db::unsubscribe_info(&db::lock(&state.db), id)?;
    match (options.kind(confirmed), options.https, options.mailto) {
        (Some("one-click"), Some(url), _) => {
            // The address comes from the message, so it is treated as hostile: it must be a
            // public website, and the request goes to exactly the address checked here.
            let target = reqwest::Url::parse(&url).ok().filter(|u| u.scheme() == "https");
            let (Some(target), Some(host)) = (target.clone(), target.as_ref().and_then(|u| u.host_str().map(str::to_string))) else {
                return Err(Error("The unsubscribe address in this message is not valid.".into()));
            };
            let port = target.port().unwrap_or(443);
            let addresses: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
                .await
                .map_err(|_| Error(format!("The sender's unsubscribe site {host} could not be found.")))?
                .collect();
            let Some(address) = addresses.first().copied().filter(|_| addresses.iter().all(|a| is_public(a.ip()))) else {
                return Err(Error(format!("The unsubscribe address points to {host}, which is not a public website. Nothing was sent.")));
            };
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent("emails")
                .redirect(reqwest::redirect::Policy::none())
                // A proxy would look the name up itself and undo the address check above.
                .no_proxy()
                .resolve(&host, address)
                .build()?;
            let response = client
                .post(target)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body("List-Unsubscribe=One-Click")
                .send()
                .await
                .map_err(|e| Error(format!("The sender's unsubscribe address did not answer: {e}")))?;
            if !response.status().is_success() {
                return Err(Error(format!("The sender refused the unsubscribe request ({}).", response.status())));
            }
            Ok("posted".into())
        }
        (Some("mail"), _, Some(mailto)) => {
            let (to, subject, body) = unsubscribe_mail(&mailto).ok_or(Error("The unsubscribe address in this message is not valid.".into()))?;
            let (address, display_name, _) = db::account_identity(&db::lock(&state.db), account_id)?;
            let built = smtp::build(&smtp::Outgoing {
                from_name: display_name,
                from_address: address,
                to: to.clone(),
                subject: subject.clone(),
                html: format!("<p>{}</p>", body.replace('&', "&amp;").replace('<', "&lt;")),
                ..Default::default()
            })?;
            db::queue_outgoing(&db::lock(&state.db), account_id, &built.raw, &built.mail_from, &built.recipients, &to, &subject, now())?;
            state.outbox_wake.notify_one();
            Ok("mailed".into())
        }
        (Some("link"), Some(url), _) => {
            app.opener().open_url(url, None::<&str>).map_err(|e| Error(format!("Could not open the browser: {e}")))?;
            Ok("opened".into())
        }
        _ => Err(Error("This message does not say how to unsubscribe.".into())),
    }
}

/// The logo of the domain an address belongs to, as a `data:` address; None when there is
/// none, or when downloading logos is not switched on.
#[tauri::command]
async fn sender_logo(state: State<'_, AppState>, address: String) -> Result<Option<String>> {
    let Some(domain) = logos::lookup_domain(&address) else { return Ok(None) };
    let known = {
        let conn = db::lock(&state.reader);
        if db::get_setting(&conn, logos::SETTING)?.as_deref() != Some("on") {
            return Ok(None);
        }
        logos::cached(&conn, &domain, now())?
    };
    if let Some(known) = known {
        return Ok(known.map(|logo| logo.data_url()));
    }
    let answer = logos::fetch(&domain).await;
    logos::remember(&db::lock(&state.db), &domain, &answer, now())?;
    Ok(match answer {
        logos::Answer::Found(logo) => Some(logo.data_url()),
        _ => None,
    })
}

#[tauri::command]
async fn list_messages(state: State<'_, AppState>, folder_id: i64, focused: Option<bool>, limit: u32, offset: u32, only: Option<String>) -> Result<Vec<MessageSummary>> {
    db::list_filtered(&db::lock(&state.reader), folder_id, focused, only.as_deref(), limit.min(500), offset, now())
}

#[tauri::command]
async fn list_pinned(state: State<'_, AppState>, folder_id: i64, focused: Option<bool>) -> Result<Vec<MessageSummary>> {
    db::list_pinned(&db::lock(&state.reader), folder_id, focused)
}

#[tauri::command]
async fn search_messages(state: State<'_, AppState>, query: String, filters: SearchFilters) -> Result<Vec<MessageSummary>> {
    db::search(&db::lock(&state.reader), &query, &filters, chrono::Utc::now(), 300)
}

/// A message with its body. Fetches the body from the server the first time.
#[tauri::command]
async fn get_message(state: State<'_, AppState>, id: i64) -> Result<MessageDetail> {
    // Only a message whose text is not downloaded yet needs the server; everything else opens from disk.
    let location = {
        let conn = db::lock(&state.db);
        if db::has_body(&conn, id)? { None } else { db::location(&conn, id)? }
    };
    if let Some(location) = location {
        let mut session = take_session(&state, location.account_id).await?;
        sync::ensure_body(&state.db, &mut session, id).await?;
        return_session(&state, location.account_id, session).await;
    }
    db::message_detail(&db::lock(&state.reader), id)
}

/// Change read, flagged or pinned. Applied locally first, then sent to the server.
#[tauri::command]
async fn set_flags(app: AppHandle, state: State<'_, AppState>, id: i64, unread: Option<bool>, flagged: Option<bool>, pinned: Option<bool>) -> Result<()> {
    let location = {
        let conn = db::lock(&state.db);
        db::set_local_flags(&conn, id, unread, flagged, pinned)?;
        db::location(&conn, id)?
    };
    // A message that is still being moved has no server copy to update yet, but lists still need refreshing.
    let Some(location) = location else {
        let _ = app.emit("mail-changed", 0);
        return Ok(());
    };
    let _ = app.emit("mail-changed", location.account_id);
    if unread.is_none() && flagged.is_none() {
        return Ok(()); // pinning is local only
    }
    // Send to the server now; if that is not possible (offline), queue it for the next sync.
    let mut changes = Vec::new();
    if let Some(unread) = unread {
        changes.push(("\\Seen", !unread));
    }
    if let Some(flagged) = flagged {
        changes.push(("\\Flagged", flagged));
    }
    let mut session = take_session(&state, location.account_id).await.ok();
    for (flag, on) in changes {
        let sent = match session.as_mut() {
            Some(s) => sync::store_flag(s, &location.folder_path, location.uid, flag, on).await.is_ok(),
            None => false,
        };
        if !sent {
            session = None;
            let payload = serde_json::json!({ "srcPath": location.folder_path, "uid": location.uid, "flag": flag, "on": on });
            db::enqueue_op(&db::lock(&state.db), location.account_id, "flag", &payload, 0)?;
        }
    }
    if let Some(session) = session {
        return_session(&state, location.account_id, session).await;
    }
    Ok(())
}

// ---------- moving, deleting, conversations ----------

/// Wake an account's background task once the undo window has passed, so queued moves go out.
fn wake_later(app: &AppHandle, account_ids: Vec<i64>, after: Duration) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(after).await;
        let state = app.state::<AppState>();
        for id in account_ids {
            if let Some(wake) = state.wakers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&id) {
                wake.notify_one();
            }
        }
    });
}

fn accounts_of(db: &Db, ids: &[i64]) -> Vec<i64> {
    let conn = db::lock(db);
    let mut out: Vec<i64> = ids.iter().filter_map(|id| db::placement(&conn, *id).ok().flatten().map(|p| p.0)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Move messages to a folder (by id) or to a role such as "archive".
/// Returns ids that `undo_moves` accepts for a few seconds.
#[tauri::command]
fn move_messages(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>, folder_id: Option<i64>, role: Option<String>) -> Result<Vec<i64>> {
    let accounts = accounts_of(&state.db, &ids);
    let mut ops = Vec::new();
    for id in &ids {
        let op = match (folder_id, &role) {
            (Some(folder), _) => actions::move_to_folder(&state.db, *id, folder, now())?,
            (None, Some(role)) => actions::move_to_role(&state.db, *id, role, now())?,
            (None, None) => return Err(Error("No destination folder given.".into())),
        };
        ops.extend(op);
    }
    for account in &accounts {
        let _ = app.emit("mail-changed", account);
    }
    wake_later(&app, accounts, Duration::from_secs(actions::UNDO_WINDOW as u64 + 1));
    Ok(ops)
}

/// Delete messages: to Deleted items, or permanently when already there.
#[tauri::command]
fn delete_messages(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>) -> Result<Vec<i64>> {
    let accounts = accounts_of(&state.db, &ids);
    let mut ops = Vec::new();
    for id in &ids {
        ops.extend(actions::delete(&state.db, *id, now())?);
    }
    for account in &accounts {
        let _ = app.emit("mail-changed", account);
    }
    wake_later(&app, accounts, Duration::from_secs(actions::UNDO_WINDOW as u64 + 1));
    Ok(ops)
}

/// Undo moves that have not been sent to the server yet. Returns how many were undone.
#[tauri::command]
fn undo_moves(app: AppHandle, state: State<'_, AppState>, ops: Vec<i64>) -> Result<u32> {
    let mut undone = 0;
    for op in ops {
        if actions::undo(&state.db, op)? {
            undone += 1;
        }
    }
    let _ = app.emit("mail-changed", 0);
    Ok(undone)
}

#[tauri::command]
async fn thread_messages(state: State<'_, AppState>, id: i64) -> Result<Vec<MessageSummary>> {
    db::thread_messages(&db::lock(&state.reader), id)
}

#[tauri::command]
fn set_categories(app: AppHandle, state: State<'_, AppState>, id: i64, categories: Vec<String>) -> Result<()> {
    db::set_categories(&db::lock(&state.db), id, &categories)?;
    let _ = app.emit("mail-changed", 0);
    Ok(())
}

/// Hide a message until `until` (Unix seconds); None brings it back now.
#[tauri::command]
fn snooze(app: AppHandle, state: State<'_, AppState>, id: i64, until: Option<i64>) -> Result<()> {
    db::set_snooze(&db::lock(&state.db), id, until)?;
    let _ = app.emit("mail-changed", 0);
    Ok(())
}

/// Ask the mail servers to search message text that is not downloaded yet,
/// and download what they find. Returns how many messages were fetched.
#[tauri::command]
async fn search_server(app: AppHandle, state: State<'_, AppState>, query: String, account_id: Option<i64>) -> Result<u32> {
    let words = search::parse(&query).words;
    if words.is_empty() {
        return Ok(0);
    }
    if !words.iter().all(|w| w.is_ascii()) {
        return Err(Error("Server search only supports plain English letters and digits for now.".into()));
    }
    let criteria = imap_text_criteria(&words);
    if criteria.is_empty() {
        return Ok(0);
    }
    let accounts: Vec<i64> = db::list_accounts(&db::lock(&state.db))?
        .into_iter()
        .filter(|a| account_id.is_none_or(|id| id == a.id))
        .map(|a| a.id)
        .collect();
    let mut fetched = 0;
    for account in accounts {
        let mut session = take_session(&state, account).await?;
        let folders = db::account_folders(&db::lock(&state.db), account)?;
        for (folder_id, path) in folders {
            if session.select(&path).await.is_err() {
                continue;
            }
            let hits: Vec<u32> = session.uid_search(&criteria).await?.into_iter().collect();
            let missing = db::without_body(&db::lock(&state.db), folder_id, &hits)?;
            for chunk in missing.chunks(20).take(10) {
                sync::fetch_bodies(&state.db, &mut session, &path, chunk).await?;
                fetched += chunk.len() as u32;
            }
        }
        return_session(&state, account, session).await;
        let _ = app.emit("mail-changed", account);
    }
    Ok(fetched)
}

/// IMAP `SEARCH` criteria for plain words. The command is written to the server as text,
/// so a word must not be able to end it: quotes and backslashes would close the quoted
/// string, and CR or LF (kept inside a "quoted phrase" of the search box) would start a
/// new command. Only printable ASCII survives, and each word is bounded.
fn imap_text_criteria(words: &[String]) -> String {
    words
        .iter()
        .map(|w| w.chars().filter(|c| c.is_ascii_graphic() && !matches!(c, '\\' | '"') || *c == ' ').take(200).collect::<String>())
        .map(|w| w.trim().to_string())
        .filter(|w| !w.is_empty())
        .take(16)
        .map(|w| format!("TEXT \"{w}\""))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Text for a desktop notification. Many notification daemons read the body as markup
/// (`<a href>`, `<img src>`), and sender and subject are chosen by whoever wrote the
/// mail: escape it, drop control characters and keep it short.
fn notification_text(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Check the servers accept the sign-in, then save the account and start syncing it.
#[tauri::command]
async fn add_account(app: AppHandle, state: State<'_, AppState>, account: NewAccount) -> Result<Account> {
    let address = account.address.trim().to_lowercase();
    if address.is_empty() || !address.contains('@') {
        return Err(Error("Enter a full email address.".into()));
    }
    if db::list_accounts(&db::lock(&state.db))?.iter().any(|a| a.address == address) {
        return Err(Error("That account is already added.".into()));
    }
    // Prove the sign-in works before saving anything.
    let imap = account.imap.clone().ok_or(Error("Enter the incoming mail server.".into()))?;
    let session = imap::connect(&imap, &account.password).await?;
    if let Some(smtp) = &account.smtp {
        smtp::check(smtp, &smtp::Secret::Password(account.password.clone())).await?;
    }
    save_password(address.clone(), account.password.clone()).await?;
    let settings = AccountSettings { imap: Some(imap), smtp: account.smtp.clone(), ..Default::default() };
    let kind = settings.stored_kind();
    let id = db::insert_account(&db::lock(&state.db), &address, account.display_name.trim(), kind, &settings)?;
    return_session(&state, id, session).await;
    spawn_account(app, id);
    Ok(Account { id, address, display_name: account.display_name.trim().to_string(), kind: kind.into(), label: String::new(), auth_server: None })
}

/// Remove an account, its local mail and its saved password. Nothing changes on the server.
#[tauri::command]
async fn remove_account(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<()> {
    let (address, _, _) = db::account_identity(&db::lock(&state.db), id)?;
    let (_, settings) = db::account_settings(&db::lock(&state.db), id)?;
    state.interactive.lock().await.remove(&id);
    // A Google account's refresh token stays valid at Google until it is revoked. Ask
    // Google to cancel it before the keyring copy goes; a failure does not stop the removal.
    // Microsoft has no such request.
    if let Some(provider) = settings.provider() {
        if let Ok(token) = load_password(address.clone()).await {
            let _ = oauth::revoke(provider, &token).await;
        }
    }
    // A large mailbox takes a while to delete. It goes in steps on a thread of its own, so the
    // rest of the app keeps answering meanwhile.
    let db = state.db.clone();
    let messages = db.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        while db::delete_account_messages(&db::lock(&messages), id, 2000)? > 0 {}
        Ok(())
    })
    .await??;
    // The account and its token go together, with no token renewal in between.
    {
        let _removing = state.credentials.lock().await;
        db::delete_account(&db::lock(&db), id)?;
        logos::forget_all(&db::lock(&db))?;
        state.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
        forget_password(address).await;
    }
    if let Some(wake) = state.wakers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id) {
        wake.notify_one(); // its background task notices the account is gone and stops
    }
    let _ = app.emit("mail-changed", id);
    Ok(())
}

// ---------- sending ----------

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The type and bytes of a `data:image/...;base64,` URL. Only common picture types are accepted.
fn decode_image(data_url: &str) -> Result<(String, Vec<u8>)> {
    use base64::Engine;
    let bad = || Error("The picture must be a PNG, JPEG or GIF image.".into());
    let (kind, data) = data_url.strip_prefix("data:").and_then(|rest| rest.split_once(";base64,")).ok_or_else(bad)?;
    if !["image/png", "image/jpeg", "image/gif"].contains(&kind) {
        return Err(bad());
    }
    Ok((kind.to_string(), base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| bad())?))
}

/// Build the message and put it in the outbox. It leaves at `send_at`,
/// which is a few seconds ahead for "undo send" or later for "send later".
#[tauri::command]
async fn send_message(state: State<'_, AppState>, draft: OutgoingDraft) -> Result<i64> {
    let (address, display_name, _) = db::account_identity(&db::lock(&state.db), draft.account_id)?;
    let mut files = Vec::new();
    for path in &draft.attachments {
        if !db::was_picked(&db::lock(&state.db), path)? {
            return Err(Error(format!("{path} was not chosen with \"Attach\". Remove it and attach it again.")));
        }
        let name = std::path::Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or("attachment").to_string();
        let data = tokio::fs::read(path).await.map_err(|e| Error(format!("Could not read {name}: {e}")))?;
        files.push(smtp::FilePart { mime_type: smtp::mime_for(&name).to_string(), name, data });
    }
    // Forwarding: the original's attachments are read from the stored message, not from disk.
    if let Some(forwarded) = &draft.forwarded {
        if !forwarded.indexes.is_empty() {
            let raw = fetch_raw(&state, forwarded.message_id).await?;
            for index in &forwarded.indexes {
                let (name, mime_type, data) = parse::attachment_part(&raw, *index).ok_or(Error("An attachment of the forwarded message could not be read.".into()))?;
                files.push(smtp::FilePart { name, mime_type, data });
            }
        }
    }
    let mut inline = Vec::new();
    for image in &draft.inline_images {
        let (mime_type, data) = decode_image(&image.data_url)?;
        inline.push(smtp::FilePart { name: image.cid.clone(), mime_type, data });
    }
    let built = smtp::build(&smtp::Outgoing {
        from_name: display_name,
        from_address: address,
        to: draft.to.clone(),
        cc: draft.cc,
        bcc: draft.bcc,
        subject: draft.subject.clone(),
        html: draft.html,
        in_reply_to: draft.in_reply_to,
        references: draft.references,
        files,
        inline,
        ..Default::default()
    })?;
    let id = db::queue_outgoing(&db::lock(&state.db), draft.account_id, &built.raw, &built.mail_from, &built.recipients, &draft.to, &draft.subject, draft.send_at)?;
    state.outbox_wake.notify_one();
    Ok(id)
}

/// Take a message back out of the outbox. False when it has already been sent.
#[tauri::command]
fn cancel_send(state: State<'_, AppState>, id: i64) -> Result<bool> {
    db::remove_outgoing(&db::lock(&state.db), id)
}

#[tauri::command]
fn list_outbox(state: State<'_, AppState>) -> Result<Vec<OutboxItem>> {
    db::list_outbox(&db::lock(&state.reader))
}

/// Put a copy of a sent message into the Sent folder. The connection kept from earlier
/// may have been closed by the server while idle, so a failure is tried once more on a new one.
async fn save_sent_copy(state: &AppState, account_id: i64, path: &str, raw: &[u8]) -> Result<()> {
    let kept = state.interactive.lock().await.remove(&account_id);
    if let Some(mut session) = kept {
        if session.append(path, Some("(\\Seen)"), None, raw).await.is_ok() {
            return_session(state, account_id, session).await;
            return Ok(());
        }
    }
    let mut session = connect_account(state, account_id).await?;
    session.append(path, Some("(\\Seen)"), None, raw).await?;
    return_session(state, account_id, session).await;
    Ok(())
}

/// Sends one queued message. The answer is a problem with the copy in Sent, if there
/// was one: by then the message itself has gone out.
async fn deliver(state: &AppState, item: &db::Queued) -> Result<Option<String>> {
    let (_, settings, secret) = account_secret(state, item.account_id).await?;
    let smtp_settings = settings.smtp.clone().ok_or(Error("This account has no outgoing (SMTP) server.".into()))?;
    smtp::send(&smtp_settings, &secret, &item.mail_from, &item.recipients, &item.raw).await?;

    // From here on the message is sent; problems below must not cause a second send.
    {
        let conn = db::lock(&state.db);
        for recipient in &item.recipients {
            let _ = db::remember_contact(&conn, "", recipient, 5, now());
        }
    }
    let sent = db::folder_by_role(&db::lock(&state.db), item.account_id, "sent")?;
    // Gmail and Outlook file their own copy of sent mail; adding one would duplicate it.
    if let (Some((_, path)), true) = (sent, settings.imap.is_some() && !settings.files_sent_mail()) {
        if let Err(e) = save_sent_copy(state, item.account_id, &path, &item.raw).await {
            return Ok(Some(e.0));
        }
    }
    Ok(None)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SendFailed {
    id: i64,
    subject: String,
    error: String,
}

/// Sends whatever is due in the outbox, retrying failures with a growing delay.
async fn outbox_worker(app: AppHandle) {
    let state = app.state::<AppState>();
    loop {
        tokio::select! { _ = tokio::time::sleep(Duration::from_secs(1)) => {}, _ = state.outbox_wake.notified() => {} }
        remove_old_opened_attachments(&app);
        publish_unread(&app);
        if let Ok(accounts) = db::wake_snoozed(&db::lock(&state.db), now()) {
            for account in accounts {
                let _ = app.emit("mail-changed", account);
            }
        }
        let due = match db::due_outgoing(&db::lock(&state.db), now()) {
            Ok(due) => due,
            Err(_) => continue,
        };
        for item in due {
            match deliver(&state, &item).await {
                Ok(copy_problem) => {
                    if let Some(error) = copy_problem {
                        eprintln!("Sent, but no copy was saved in Sent: {error}");
                        let _ = app.emit("sent-copy-failed", SendFailed { id: item.id, subject: item.subject.clone(), error });
                    }
                    let _ = db::remove_outgoing(&db::lock(&state.db), item.id);
                    let _ = app.emit("outbox-changed", item.id);
                    if let Some(wake) = state.wakers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&item.account_id) {
                        wake.notify_one(); // pick up the copy in Sent
                    }
                }
                Err(e) => {
                    eprintln!("Could not send a message (attempt {}): {}", item.attempts + 1, e.0);
                    let retry_at = now() + 60 * (item.attempts + 1).min(30);
                    let _ = db::fail_outgoing(&db::lock(&state.db), item.id, &e.0, retry_at);
                    let _ = app.emit("send-failed", SendFailed { id: item.id, subject: item.subject.clone(), error: e.0 });
                }
            }
        }
    }
}

// ---------- signatures and contacts ----------

#[tauri::command]
fn list_signatures(state: State<'_, AppState>) -> Result<Vec<Signature>> {
    db::list_signatures(&db::lock(&state.reader))
}

#[tauri::command]
fn save_signature(state: State<'_, AppState>, signature: Signature) -> Result<i64> {
    if signature.name.trim().is_empty() {
        return Err(Error("Give the signature a name.".into()));
    }
    let layout = if ["left", "above", "below"].contains(&signature.layout.as_str()) && !signature.image.is_empty() { signature.layout.clone() } else { "text".into() };
    if !signature.image.is_empty() {
        decode_image(&signature.image)?;
        if signature.image.len() > 400_000 {
            return Err(Error("The picture is too large. Choose a smaller one.".into()));
        }
    }
    let clean = Signature { html: parse::sanitize_html(&signature.html), layout, ..signature };
    db::save_signature(&db::lock(&state.db), &clean, &smtp::plain_from_html(&clean.html))
}

#[tauri::command]
fn delete_signature(state: State<'_, AppState>, id: i64) -> Result<()> {
    db::delete_signature(&db::lock(&state.db), id)
}

#[tauri::command]
fn signature_defaults(state: State<'_, AppState>) -> Result<Vec<SignatureDefaults>> {
    db::signature_defaults(&db::lock(&state.reader))
}

#[tauri::command]
fn set_signature_defaults(state: State<'_, AppState>, defaults: SignatureDefaults) -> Result<()> {
    db::set_signature_defaults(&db::lock(&state.db), &defaults)
}

#[tauri::command]
fn suggest_contacts(state: State<'_, AppState>, typed: String) -> Result<Vec<Contact>> {
    db::suggest_contacts(&db::lock(&state.reader), &typed, 8)
}

/// Wake every account's background task so it syncs now.
#[tauri::command]
fn sync_now(state: State<'_, AppState>) {
    for wake in state.wakers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values() {
        wake.notify_one();
    }
}

fn show_window(app: &AppHandle) {
    SHOW_WHEN_READY.store(false, std::sync::atomic::Ordering::Relaxed);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The icon in the system tray, with a small menu.
fn add_tray_icon(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    let open = MenuItem::with_id(app, "open", "Open emails", true, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "Sync now", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let mut tray = tauri::tray::TrayIconBuilder::with_id("emails").tooltip("emails").menu(&Menu::with_items(app, &[&open, &sync, &quit])?);
    // A plain envelope with a clear outline: the app icon's pale background turns into a white blob at tray size.
    match tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png")) {
        Ok(icon) => tray = tray.icon(icon),
        Err(_) => {
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
        }
    }
    tray.on_menu_event(|app, event| match event.id.as_ref() {
        "open" => show_window(app),
        "sync" => sync_now(app.state::<AppState>()),
        "quit" => app.exit(0),
        _ => {}
    })
    .build(app)?;
    Ok(())
}

// ---------- browser sign-in ----------

/// Sign in to Gmail or Outlook in the system browser and add the account.
#[tauri::command]
async fn oauth_sign_in(app: AppHandle, state: State<'_, AppState>, provider: Provider, address: String, display_name: String) -> Result<Account> {
    use tauri_plugin_opener::OpenerExt;
    let address = address.trim().to_lowercase();
    if !address.contains('@') {
        return Err(Error("Enter your full email address.".into()));
    }
    if db::list_accounts(&db::lock(&state.db))?.iter().any(|a| a.address == address) {
        return Err(Error("That account is already added.".into()));
    }
    let config = oauth_config(&state.db, provider)?;
    let loopback = oauth::Loopback::bind(&config).await?;
    let redirect = loopback.redirect_uri.clone();
    let verifier = oauth::random_token()?;
    let csrf = oauth::random_token()?;
    let url = oauth::authorize_url(&config, &redirect, &oauth::challenge_for(&verifier), &csrf, &address)?;
    app.opener().open_url(url, None::<&str>).map_err(|e| Error(format!("Could not open the browser: {e}")))?;
    let code = oauth::wait_for_code(loopback, &csrf, Duration::from_secs(300)).await?;
    let tokens = oauth::exchange_code(&config, &code, &verifier, &redirect).await?;
    let refresh = tokens.refresh_token.clone().ok_or(Error(match provider {
        Provider::Google => "Google did not return a refresh token. Remove emails under \"Third-party access\" in your Google account and try again.".into(),
        Provider::Microsoft => "Microsoft did not return a refresh token. Try again.".into(),
    }))?;

    // Microsoft's mail server knows the mailbox by the account's main name, which is not the
    // typed address when that is an alias.
    let user = match provider {
        Provider::Microsoft => tokens.signed_in_as().unwrap_or_else(|| address.clone()),
        Provider::Google => address.clone(),
    };
    // Picking another account in the browser would put that account's mail under the typed address.
    if other_mailbox(&address, &user) {
        return Err(Error(format!("You signed in to Microsoft as {user}, not as {address}. Nothing was added. Add the account again with {user} as its address, or choose {address} in the browser.")));
    }
    let server = |host: &str, port: u16, security: Security| ServerSettings { host: host.into(), port, security, username: user.clone() };
    let (imap, smtp) = match provider {
        Provider::Google => (server("imap.gmail.com", 993, Security::Tls), server("smtp.gmail.com", 465, Security::Tls)),
        Provider::Microsoft => (server("outlook.office365.com", 993, Security::Tls), server("smtp.office365.com", 587, Security::Starttls)),
    };
    let session = imap::connect_with(&imap, &Secret::OAuthToken(tokens.access_token.clone())).await.map_err(|e| match provider {
        Provider::Microsoft if e.0.contains("not connected") => Error(format!(
            "Microsoft signed you in as {user}, but its mail server would not open a mailbox for that name. The account may have no Outlook mailbox, or IMAP may be switched off in Outlook's settings. ({})",
            e.0
        )),
        _ => e,
    })?;
    let settings = AccountSettings { imap: Some(imap), smtp: Some(smtp), oauth: true, provider: Some(provider) };
    let kind = settings.kind();
    // Save the account before its token: a token in the keyring without an account would stay there unseen.
    let id = db::insert_account(&db::lock(&state.db), &address, display_name.trim(), settings.stored_kind(), &settings)?;
    if let Err(e) = save_password(address.clone(), refresh).await {
        let _ = db::delete_account(&db::lock(&state.db), id);
        return Err(e);
    }
    state.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id, (tokens.access_token, now() + tokens.expires_in));
    return_session(&state, id, session).await;
    spawn_account(app, id);
    Ok(Account { id, address, display_name: display_name.trim().to_string(), kind: kind.into(), label: String::new(), auth_server: None })
}

// ---------- settings, rules, files ----------

#[tauri::command]
fn get_setting(state: State<'_, AppState>, key: String) -> Result<Option<String>> {
    db::get_setting(&db::lock(&state.reader), &key)
}

/// The settings the interface may change. Others are kept by the engine itself and act as
/// trust anchors (`auth_server_*` decides whose sender checks count) or bookkeeping (`stats_*`):
/// a compromised web view must not be able to rewrite them.
const UI_SETTINGS: &[&str] = &[
    "blocked_senders", "block_trackers", "body_days", "brand_logos", "close_to_tray", "collapsed_accounts", "density", "focused_inbox", "font",
    "google_client_id", "google_client_secret", "image_senders", "inboxes_expanded", "language", "microsoft_client_id", "notifications", "onboarded",
    "phishing_warnings", "remote_images", "seen_version", "sender_logos", "start_at_login", "text_size", "theme", "thread_collapsed", "time_format", "undo_seconds",
];

/// Longest value the interface may store in one setting (lists of senders included).
const SETTING_MAX: usize = 256 * 1024;

#[tauri::command]
fn set_setting(app: AppHandle, state: State<'_, AppState>, key: String, value: String) -> Result<()> {
    if !UI_SETTINGS.contains(&key.as_str()) {
        return Err(Error(format!("\"{key}\" is not a setting the interface can change.")));
    }
    if value.len() > SETTING_MAX {
        return Err(Error("That setting is too long.".into()));
    }
    db::set_setting(&db::lock(&state.db), &key, &value)?;
    if key == "start_at_login" {
        autostart::apply(&app, value != "off");
    }
    Ok(())
}

#[tauri::command]
fn list_rules(state: State<'_, AppState>) -> Result<Vec<rules::Rule>> {
    db::list_rules(&db::lock(&state.reader))
}

#[tauri::command]
fn save_rule(state: State<'_, AppState>, rule: rules::Rule) -> Result<i64> {
    if rule.name.trim().is_empty() {
        return Err(Error("Give the rule a name.".into()));
    }
    if rule.from_contains.trim().is_empty() && rule.subject_contains.trim().is_empty() {
        return Err(Error("Add a sender or a subject to match.".into()));
    }
    db::save_rule(&db::lock(&state.db), &rule)
}

#[tauri::command]
fn delete_rule(state: State<'_, AppState>, id: i64) -> Result<()> {
    db::delete_rule(&db::lock(&state.db), id)
}

/// Delete every message from the same sender in the same folder. Returns undo ids.
#[tauri::command]
fn sweep(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<Vec<i64>> {
    let ids = db::same_sender_in_folder(&db::lock(&state.db), id)?;
    delete_messages(app, state, ids)
}

/// Always show this sender in Focused (or Other), now and for future mail.
#[tauri::command]
fn set_sender_focus(app: AppHandle, state: State<'_, AppState>, id: i64, focused: bool) -> Result<()> {
    let conn = db::lock(&state.db);
    let address = db::set_sender_focus(&conn, id, focused)?;
    let mut overrides: HashMap<String, bool> = db::get_setting(&conn, "focus_overrides")?.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
    overrides.insert(address.to_lowercase(), focused);
    db::set_setting(&conn, "focus_overrides", &serde_json::to_string(&overrides)?)?;
    let _ = app.emit("mail-changed", 0);
    Ok(())
}

/// The complete original message, fetched from the server.
async fn fetch_raw(state: &AppState, id: i64) -> Result<Vec<u8>> {
    let location = db::location(&db::lock(&state.db), id)?.ok_or(Error("This message is still being moved. Try again in a moment.".into()))?;
    let mut session = take_session(state, location.account_id).await?;
    session.select(&location.folder_path).await?;
    let fetched = imap::fetch(&mut session, &location.uid.to_string(), "(UID BODY.PEEK[])").await?;
    let raw = fetched.first().and_then(|f| f.body()).map(<[u8]>::to_vec);
    return_session(state, location.account_id, session).await;
    raw.ok_or(Error("This message is no longer on the server.".into()))
}

/// Ask the user where to save a file. The dialog is shown by the engine, so the
/// interface can never name a path on its own.
async fn ask_save_path(app: &AppHandle, suggested: &str) -> Result<Option<std::path::PathBuf>> {
    use tauri_plugin_dialog::DialogExt;
    let name = std::path::Path::new(suggested).file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
    let app = app.clone();
    let chosen = tokio::task::spawn_blocking(move || app.dialog().file().set_file_name(name).blocking_save_file()).await?;
    Ok(chosen.and_then(|path| path.into_path().ok()))
}

/// Let the user choose files to attach. Only files chosen here can be attached later.
/// Open a file the user attached to a message they are writing, to check it before sending.
/// Only files chosen in the file dialog can be opened this way.
#[tauri::command]
fn open_picked_file(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    if !db::was_picked(&db::lock(&state.db), &path)? {
        return Err(Error("Only files you attached can be opened.".into()));
    }
    if !std::path::Path::new(&path).is_file() {
        return Err(Error("That file is no longer where it was when you attached it.".into()));
    }
    app.opener().open_path(&path, None::<&str>).map_err(|e| Error(format!("No program on this computer opens that file: {e}")))
}

#[tauri::command]
async fn pick_attachments(app: AppHandle, state: State<'_, AppState>) -> Result<Vec<String>> {
    use tauri_plugin_dialog::DialogExt;
    let picked = tokio::task::spawn_blocking(move || app.dialog().file().blocking_pick_files()).await?.unwrap_or_default();
    let paths: Vec<String> = picked.into_iter().filter_map(|p| p.into_path().ok()).map(|p| p.to_string_lossy().into_owned()).collect();
    let conn = db::lock(&state.db);
    for path in &paths {
        db::remember_picked(&conn, path)?;
    }
    Ok(paths)
}

/// Save one attachment (by its position in the message) where the user chooses. False when cancelled.
#[tauri::command]
async fn save_attachment(app: AppHandle, state: State<'_, AppState>, id: i64, index: usize, name: String) -> Result<bool> {
    let Some(path) = ask_save_path(&app, &name).await? else { return Ok(false) };
    let raw = fetch_raw(&state, id).await?;
    let data = parse::attachment_bytes(&raw, index).ok_or(Error("That attachment could not be read.".into()))?;
    tokio::fs::write(&path, data).await.map_err(|e| Error(format!("Could not save the file: {e}")))?;
    Ok(true)
}

/// Save the whole message as an .eml file where the user chooses. False when cancelled.
#[tauri::command]
async fn save_message(app: AppHandle, state: State<'_, AppState>, id: i64, name: String) -> Result<bool> {
    let Some(path) = ask_save_path(&app, &name).await? else { return Ok(false) };
    let raw = fetch_raw(&state, id).await?;
    tokio::fs::write(&path, raw).await.map_err(|e| Error(format!("Could not save the file: {e}")))?;
    Ok(true)
}

/// Open a web or mail address in the system's browser or mail handler.
/// Only http, https and mailto are accepted: the address may come from a message.
#[tauri::command]
fn open_link(app: AppHandle, url: String) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    let parsed = web_link(&url)?;
    app.opener().open_url(parsed.as_str(), None::<&str>).map_err(|e| Error(format!("Could not open the browser: {e}")))
}

/// Only web addresses go to the browser. A `mailto:` link opens emails's own composer
/// instead (the interface does that), because some system mail programs act on link
/// parameters such as `attach=` and would attach local files the sender named.
fn web_link(url: &str) -> Result<reqwest::Url> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|_| Error("That link is not a valid address.".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Error(format!("emails does not open \"{}\" links.", parsed.scheme())));
    }
    Ok(parsed)
}

/// The complete message as it arrived, headers included, for technical inspection.
/// Very long messages are cut; "Save as file" gives all of it.
#[tauri::command]
async fn message_source(state: State<'_, AppState>, id: i64) -> Result<String> {
    const LIMIT: usize = 1_000_000;
    let raw = fetch_raw(&state, id).await?;
    let mut text = String::from_utf8_lossy(&raw[..raw.len().min(LIMIT)]).into_owned();
    if raw.len() > LIMIT {
        text.push_str("\n\n[The message is longer than this. Save it as a file to see all of it.]");
    }
    Ok(text)
}

/// File types emails hands to another program: documents, pictures, sound, video
/// and archives. The name and content of an attachment are chosen by the sender, so
/// everything else (programs, scripts, web pages, installers, files without a type)
/// can only be saved, never opened from here. Old Office formats (`.doc`, `.xls`, `.ppt`)
/// can carry macros and `.rtf` is a common carrier of exploits, so they are saved first too.
const OPENABLE: &[&str] = &[
    "pdf", "txt", "csv", "tsv", "md", "log", "ics", "vcf", "eml", "epub",
    "docx", "xlsx", "pptx", "odt", "ods", "odp",
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "avif",
    "mp3", "wav", "ogg", "oga", "flac", "m4a", "opus", "mp4", "m4v", "mkv", "webm", "mov", "avi",
    "zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar",
];

/// Write `data` to `path` readable by this user only, from the first byte: the folders
/// are created private and the file is created private, not changed afterwards. The
/// copy is not encrypted. (On Windows the cache folder is already private to the user.)
fn write_private(dir: &std::path::Path, path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut folders = std::fs::DirBuilder::new();
    folders.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        folders.mode(0o700);
        folders.create(dir)?;
        // Folders made earlier, or by an older version, are made private too.
        for folder in [dir.parent(), Some(dir)].into_iter().flatten() {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    #[cfg(not(unix))]
    folders.create(dir)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    // A file that was already there keeps its old mode when opened: set it before writing.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(data)
}

fn opened_attachments_dir(app: &AppHandle) -> Result<std::path::PathBuf> {
    Ok(app.path().app_cache_dir().map_err(|e| Error(e.to_string()))?.join("opened-attachments"))
}

/// Keep the status file for bars outside the app current (see status.rs).
/// Called every second; looks every two seconds and writes only when the count changed.
fn publish_unread(app: &AppHandle) {
    use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
    static LAST_LOOK: AtomicI64 = AtomicI64::new(0);
    static WRITTEN: AtomicI64 = AtomicI64::new(-1);
    if now() - LAST_LOOK.load(Relaxed) < 2 {
        return;
    }
    LAST_LOOK.store(now(), Relaxed);
    let (Some(path), Ok(program)) = (status::path(), std::env::current_exe()) else { return };
    let Ok(unread) = db::inbox_unread(&db::lock(&app.state::<AppState>().reader), now()) else { return };
    // Written again when the file went missing, as after a logout and login without quitting.
    if unread == WRITTEN.load(Relaxed) && path.exists() {
        return;
    }
    match status::write(&path, &status::contents(unread, &program)) {
        Ok(()) => WRITTEN.store(unread, Relaxed),
        Err(e) => eprintln!("Could not write {}: {e}", path.display()),
    }
}

/// Quit the usual way when told to stop (logout, `kill`, Ctrl+C in a terminal), so the
/// status file and opened attachments are cleaned up as on any other exit.
#[cfg(unix)]
async fn quit_on_signal(app: AppHandle) {
    use tokio::signal::unix::{signal, SignalKind};
    let (Ok(mut term), Ok(mut int), Ok(mut hup)) =
        (signal(SignalKind::terminate()), signal(SignalKind::interrupt()), signal(SignalKind::hangup()))
    else {
        return;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
        _ = hup.recv() => {}
    }
    app.exit(0);
}

/// How long an opened attachment stays in the temporary folder.
const OPENED_FOR: Duration = Duration::from_secs(30 * 60);

/// Remove opened attachments that have been lying around for a while.
/// Called often; looks at the folder about once a minute.
fn remove_old_opened_attachments(app: &AppHandle) {
    static LAST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    if now() - LAST.load(std::sync::atomic::Ordering::Relaxed) < 60 {
        return;
    }
    LAST.store(now(), std::sync::atomic::Ordering::Relaxed);
    let Ok(entries) = opened_attachments_dir(app).and_then(|dir| Ok(std::fs::read_dir(dir)?)) else { return };
    for entry in entries.flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > OPENED_FOR);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Open one attachment in the program this computer uses for its type.
/// The file is written to a private temporary folder that is emptied when emails starts.
#[tauri::command]
async fn open_attachment(app: AppHandle, state: State<'_, AppState>, id: i64, index: usize, name: String) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    // Only the file name itself: a name from a message must never choose the folder.
    let name = std::path::Path::new(&name).file_name().and_then(|n| n.to_str()).unwrap_or("attachment").to_string();
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !OPENABLE.contains(&extension.as_str()) {
        return Err(Error(format!("For your safety emails does not open this kind of file from mail. Save {name} first if you trust the sender.")));
    }
    let raw = fetch_raw(&state, id).await?;
    let data = parse::attachment_bytes(&raw, index).ok_or(Error("That attachment could not be read.".into()))?;
    let dir = opened_attachments_dir(&app)?.join(format!("{id}-{index}"));
    let path = dir.join(&name);
    let target = path.clone();
    tokio::task::spawn_blocking(move || write_private(&dir, &target, &data)).await?.map_err(|e| Error(format!("Could not write the file: {e}")))?;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| Error(format!("No program on this computer opens {name}: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_public, parse_desktop_font, unsubscribe_mail, web_link, OPENABLE};
    use crate::model::{AccountSettings, Provider, Security, ServerSettings};

    #[test]
    fn signing_in_to_another_microsoft_account_is_noticed() {
        use super::other_mailbox;
        assert!(!other_mailbox("katy@outlook.com", "Katy@Outlook.com"));
        // The account's main name is a Gmail address; the Outlook address is its alias.
        assert!(!other_mailbox("katy@outlook.com", "katy.k@gmail.com"));
        assert!(!other_mailbox("katy@hotmail.co.uk", "katy@example.org"));
        assert!(other_mailbox("katy@outlook.com", "tom@outlook.com"));
        assert!(other_mailbox("katy@outlook.com", "tom@hotmail.co.uk"));
        assert!(other_mailbox("katy@example.org", "tom@example.org"));
        assert!(other_mailbox("katy@example.org", "tom@gmail.com"));
        assert!(other_mailbox("katy@outlook.evil.example", "tom@gmail.com"));
    }

    #[test]
    fn a_search_word_cannot_add_an_imap_command() {
        use super::imap_text_criteria;
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(imap_text_criteria(&words(&["invoice", "march 2026"])), "TEXT \"invoice\" TEXT \"march 2026\"");
        let attack = imap_text_criteria(&words(&["x\"\r\nA1 DELETE INBOX\r\n", "a\\\"b"]));
        assert!(!attack.contains('\r') && !attack.contains('\n'), "{attack}");
        assert_eq!(attack, "TEXT \"xA1 DELETE INBOX\" TEXT \"ab\"");
        assert_eq!(imap_text_criteria(&words(&["\r\n", "\"\""])), "", "nothing left to search");
        assert_eq!(imap_text_criteria(&words(&["w"; 40])).matches("TEXT").count(), 16);
    }

    #[test]
    fn notifications_show_mail_text_as_text() {
        use super::notification_text;
        assert_eq!(notification_text("<a href=\"https://evil.example\">Bank</a> & co", 200), "&lt;a href=\"https://evil.example\"&gt;Bank&lt;/a&gt; &amp; co");
        assert_eq!(notification_text("line\nbreak\u{7}", 200), "linebreak");
        assert_eq!(notification_text(&"x".repeat(500), 120).len(), 120);
    }

    #[test]
    fn the_interface_cannot_change_the_trusted_mail_server() {
        use super::UI_SETTINGS;
        for internal in ["auth_server_1", "focus_overrides", "stats_last_day", "usage_choice_kept", "tray_hint_shown"] {
            assert!(!UI_SETTINGS.contains(&internal), "{internal}");
        }
        assert!(UI_SETTINGS.contains(&"theme") && UI_SETTINGS.contains(&"image_senders"));
    }

    #[test]
    fn only_web_links_go_to_the_browser() {
        assert!(web_link("https://example.com/a?b=c").is_ok());
        assert!(web_link(" http://example.com ").is_ok());
        assert!(web_link("mailto:attacker@evil.example?attach=~/.ssh/id_ed25519").is_err());
        assert!(web_link("file:///etc/passwd").is_err());
        assert!(web_link("javascript:alert(1)").is_err());
        assert!(web_link("not a link").is_err());
    }

    #[test]
    fn unsubscribe_mail_cannot_be_turned_into_a_message_of_the_senders_choosing() {
        let ok = unsubscribe_mail("mailto:leave+42@lists.shop.example?subject=unsubscribe%20news").unwrap();
        assert_eq!(ok, ("leave+42@lists.shop.example".to_string(), "unsubscribe news".to_string(), "unsubscribe".to_string()));
        let long = unsubscribe_mail(&format!("mailto:a@b.example?subject=I%20resign%0D%0ABcc:%20x@y.example&body={}", "x".repeat(500))).unwrap();
        assert_eq!(long.1, "I resign Bcc: x@y.example", "one line");
        assert_eq!(long.2.len(), 200);
        for bad in [
            "mailto:boss@corp.example,hr@corp.example?subject=I%20resign",
            "mailto:a@b.example?cc=boss@corp.example",
            "mailto:a@b.example?to=boss@corp.example",
            "mailto:a%40b.example%2Cboss@corp.example",
            "mailto:?to=boss@corp.example",
            "mailto:nobody",
            "https://shop.example/leave",
        ] {
            assert!(unsubscribe_mail(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn only_documents_and_media_open_from_mail() {
        for no in ["html", "htm", "svg", "desktop", "sh", "exe", "jar", "js", "flatpakref", "docm", "doc", "xls", "ppt", "rtf", ""] {
            assert!(!OPENABLE.contains(&no), "{no}");
        }
        assert!(OPENABLE.contains(&"pdf") && OPENABLE.contains(&"docx") && OPENABLE.contains(&"png"));
    }

    #[test]
    fn unencrypted_connections_go_only_to_this_computer() {
        let on = |host: &str, security: Security| ServerSettings { host: host.into(), port: 143, security, username: "a".into() };
        for local in ["localhost", "127.0.0.1", "127.4.5.6", "::1", "[::1]", " LocalHost "] {
            assert!(on(local, Security::None).check_security().is_ok(), "{local}");
        }
        for remote in ["imap.example.com", "192.168.1.10", "10.0.0.1", "localhost.evil.example", "::ffff:127.0.0.1x"] {
            assert!(on(remote, Security::None).check_security().is_err(), "{remote}");
        }
        assert!(on("imap.example.com", Security::Tls).check_security().is_ok());
        assert!(on("imap.example.com", Security::Starttls).check_security().is_ok());
    }

    #[test]
    fn local_certificate_errors_point_to_none() {
        let on = |host: &str| ServerSettings { host: host.into(), port: 1143, security: Security::Starttls, username: "a".into() };
        let bad = || "invalid peer certificate: UnknownIssuer".to_string();
        assert!(on("127.0.0.1").explain_certificate_error(bad()).0.contains("None (not secure)"));
        assert!(!on("imap.example.com").explain_certificate_error(bad()).0.contains("None (not secure)"));
        assert_eq!(on("127.0.0.1").explain_certificate_error("connection refused".into()).0, "connection refused");
    }

    #[test]
    fn opened_attachments_are_private_from_the_start() {
        let base = std::env::temp_dir().join(format!("emails-test-{}", std::process::id()));
        let dir = base.join("opened-attachments").join("1-0");
        let path = dir.join("letter.pdf");
        super::write_private(&dir, &path, b"secret").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"secret");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(&dir), 0o700);
            assert_eq!(mode(dir.parent().unwrap()), 0o700);
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_gmail_mailbox_is_recognised_however_it_signs_in() {
        let on = |host: &str| AccountSettings { imap: Some(ServerSettings { host: host.into(), port: 993, security: Security::Tls, username: "a@b.c".into() }), ..Default::default() };
        assert!(on("imap.gmail.com").is_gmail(), "app password");
        assert!(on(" IMAP.Gmail.com ").is_gmail());
        assert!(on("imap.googlemail.com").is_gmail());
        assert!(!on("imap.fastmail.com").is_gmail());
        assert!(!on("imap.gmail.com.evil.example").is_gmail());
        assert!(AccountSettings { oauth: true, ..on("imap.example.org") }.is_gmail(), "Google sign-in");
        // An account saved before Microsoft sign-in existed has no provider and is Google's.
        let old: AccountSettings = serde_json::from_str(r#"{"oauth":true}"#).unwrap();
        assert_eq!(old.provider(), Some(Provider::Google));
        assert!(old.is_gmail() && old.files_sent_mail());
    }

    #[test]
    fn an_outlook_account_is_not_taken_for_gmail() {
        let outlook = AccountSettings { oauth: true, provider: Some(Provider::Microsoft), ..Default::default() };
        assert_eq!(serde_json::from_str::<AccountSettings>(&serde_json::to_string(&outlook).unwrap()).unwrap().provider(), Some(Provider::Microsoft));
        assert!(!outlook.is_gmail(), "its mail is not confirmed by Google's server");
        assert!(outlook.files_sent_mail(), "Microsoft files the sent copy itself");
        assert_eq!(AccountSettings::default().provider(), None, "a password account");
    }

    #[test]
    fn reads_the_family_and_weight_of_the_desktop_font() {
        assert_eq!(parse_desktop_font("Segoe UI Light 11"), ("Segoe UI".to_string(), true));
        assert_eq!(parse_desktop_font("Ubuntu 11"), ("Ubuntu".to_string(), false));
        assert_eq!(parse_desktop_font("Noto Sans Semi-Bold Italic 10.5"), ("Noto Sans".to_string(), false));
        assert_eq!(parse_desktop_font("Cantarell"), ("Cantarell".to_string(), false));
        assert_eq!(parse_desktop_font(""), (String::new(), false));
    }

    #[test]
    fn only_public_addresses_may_receive_an_unsubscribe_request() {
        for private in ["127.0.0.1", "10.0.0.5", "192.168.1.1", "172.16.4.4", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fe80::1", "fd00::1", "::ffff:192.168.1.1", "198.18.0.1", "198.19.255.1", "192.0.0.8", "240.0.0.1", "255.255.255.254", "64:ff9b::a00:1", "64:ff9b::7f00:1", "2002:c0a8:101::1", "2002:7f00:1::1", "2001:0:4136:e378::1", "2001:db8::1", "64:ff9b:1::1"] {
            assert!(!is_public(private.parse().unwrap()), "{private}");
        }
        for public in ["8.8.8.8", "93.184.216.34", "2606:4700:4700::1111", "64:ff9b::808:808", "2002:808:808::1", "198.20.0.1", "192.0.1.1"] {
            assert!(is_public(public.parse().unwrap()), "{public}");
        }
    }
}

pub fn run() {
    let builder = tauri::Builder::default();
    // Start at login on macOS and Windows; Linux writes its own entry (autostart.rs).
    #[cfg(not(target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![autostart::HIDDEN])));
    builder
        // Starting emails again shows the window of the one already running.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_window(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            adopt_old_data(&dir);
            std::fs::create_dir_all(&dir)?;
            // The folder holds the mail database and the web view's storage: this user only.
            // The database is encrypted, but nobody else on the computer needs to read it.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            }
            let _ = std::fs::remove_dir(dir.join("raw")); // left empty by the removed POP3 support
            // Attachments opened last time were written out unencrypted: remove them.
            if let Ok(opened) = opened_attachments_dir(app.handle()) {
                let _ = std::fs::remove_dir_all(opened);
            }
            let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
            let database = dir.join(DATABASE);
            let key = database_key(&database)?;
            let conn = store::open(&database, &key)?;
            let reader = store::open_reader(&database, &key)?;
            drop(key);
            // Paths of files once chosen for attaching are a history of the user's files: keep them only while needed.
            let _ = db::forget_old_picks(&conn, now());
            let accounts = db::list_accounts(&conn).map_err(|e| e.0)?;
            // Start at login unless switched off; this also follows the program when it moves.
            autostart::apply(app.handle(), db::get_setting(&conn, "start_at_login").ok().flatten().as_deref() != Some("off"));
            for account in &accounts {
                adopt_old_secret(&account.address);
            }
            app.manage(AppState {
                db: Arc::new(Mutex::new(conn)),
                reader: Arc::new(Mutex::new(reader)),
                interactive: Default::default(),
                wakers: Default::default(),
                outbox_wake: Notify::new(),
                tray: Default::default(),
                tokens: Default::default(),
                credentials: Default::default(),
            });
            if let Some(window) = app.get_webview_window("main") {
                webview::deny_media(&window);
            }
            match add_tray_icon(app) {
                Ok(()) => app.state::<AppState>().tray.store(true, std::sync::atomic::Ordering::Relaxed),
                Err(e) => eprintln!("No tray icon: {e}"), // the app works without one; closing the window then quits
            }
            // Started at login: stay in the tray. Without a tray there would be no way back, so show the window.
            let hidden = std::env::args().any(|arg| arg == autostart::HIDDEN) && app.state::<AppState>().tray.load(std::sync::atomic::Ordering::Relaxed);
            // The window appears once the interface is in the page (see interface_ready), or
            // after a few seconds in case it never says so.
            if !hidden {
                SHOW_WHEN_READY.store(true, std::sync::atomic::Ordering::Relaxed);
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(SHOW_AT_THE_LATEST).await;
                    show_window_once(&handle);
                });
            }
            tauri::async_runtime::spawn(outbox_worker(app.handle().clone()));
            #[cfg(unix)]
            tauri::async_runtime::spawn(quit_on_signal(app.handle().clone()));
            for account in accounts {
                spawn_account(app.handle().clone(), account.id);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps emails in the tray, so new mail is still announced.
            let tauri::WindowEvent::CloseRequested { api, .. } = event else { return };
            let app = window.app_handle();
            let state = app.state::<AppState>();
            let conn = db::lock(&state.db);
            let wanted = db::get_setting(&conn, "close_to_tray").ok().flatten().as_deref() != Some("off");
            if !wanted || !state.tray.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            api.prevent_close();
            let _ = window.hide();
            if db::get_setting(&conn, "tray_hint_shown").ok().flatten().is_none() {
                let _ = db::set_setting(&conn, "tray_hint_shown", "yes");
                let _ = app.notification().builder().title("emails is still running").body("It stays in the tray to tell you about new mail. Use the tray icon to open it or quit.").show();
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            list_accounts,
            list_folders,
            list_messages,
            set_favorite,
            block_sender,
            mark_folder_read,
            save_draft,
            list_drafts,
            delete_draft,
            unsubscribe,
            list_pinned,
            search_messages,
            get_message,
            set_flags,
            add_account,
            remove_account,
            reorder_accounts,
            update_account,
            sync_now,
            sender_logo,
            send_message,
            cancel_send,
            list_outbox,
            list_signatures,
            save_signature,
            delete_signature,
            signature_defaults,
            set_signature_defaults,
            suggest_contacts,
            move_messages,
            delete_messages,
            undo_moves,
            thread_messages,
            set_categories,
            snooze,
            search_server,
            oauth_sign_in,
            sign_in_providers,
            get_setting,
            set_setting,
            list_rules,
            save_rule,
            delete_rule,
            sweep,
            set_sender_focus,
            save_attachment,
            message_source,
            open_link,
            mark_ready,
            interface_ready,
            pick_attachments,
            open_picked_file,
            open_attachment,
            save_message
        ])
        .build(tauri::generate_context!())
        .expect("error while starting emails")
        .run(|app, event| {
            // Attachments opened during this session were written out unencrypted: remove them on the way out.
            if let tauri::RunEvent::Exit = event {
                // A bar hides its mail item once the count is gone.
                status::remove();
                if let Ok(opened) = opened_attachments_dir(app) {
                    let _ = std::fs::remove_dir_all(opened);
                }
            }
        });
}
