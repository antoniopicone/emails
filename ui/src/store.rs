//! The state of the interface and everything that changes it.
//!
//! One `Store` of signals is shared through Leptos' context. Views read the signals they
//! need and redraw only when those change. Requests to the engine are numbered, so only
//! the latest request of each kind may write its answer.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use futures::future::{FutureExt, LocalBoxFuture, Shared};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::dates::{self, now_seconds};
use crate::dom::{escape, paragraphs};
use crate::i18n::{count, t, tf};
use crate::model::*;

/// Folder id that stands for the inboxes of every account together.
pub const ALL_INBOXES: i64 = -1;
const PAGE: u32 = 100;
const TOAST_MS: u64 = 7000;
/// How many messages at the top of a list are made ready in advance.
const PREFETCH_TOP: usize = 12;
const CACHE_SIZE: usize = 300;

/// The settings read at start; the interface keeps them as strings, like the engine.
pub const SETTING_KEYS: &[&str] = &[
    "theme",
    "density",
    "body_days",
    "notifications",
    "undo_seconds",
    "google_client_id",
    "google_client_secret",
    "microsoft_client_id",
    "block_trackers",
    "phishing_warnings",
    "brand_logos",
    "sender_logos",
    "close_to_tray",
    "start_at_login",
    "focused_inbox",
    "image_senders",
    "remote_images",
    "collapsed_accounts",
    "inboxes_expanded",
    "blocked_senders",
    "font",
    "text_size",
    "time_format",
    "onboarded",
    "thread_collapsed",
    "seen_version",
];

pub type Action = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    /// Optional button, such as Undo.
    pub action: Option<(String, Action)>,
    /// When set (milliseconds), the text is a countdown to this moment.
    pub sends_at: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dialog {
    AddAccount,
    Settings,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WhatsNew {
    pub version: String,
    pub changes: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SelectMode {
    Single,
    Toggle,
    Range,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReplyKind {
    Reply,
    ReplyAll,
    Forward,
}

/// A message already read from the engine, with its conversation.
#[derive(Clone)]
struct Opened {
    detail: MessageDetail,
    thread: Vec<MessageSummary>,
}

type Loading = Shared<LocalBoxFuture<'static, Result<Opened, String>>>;

thread_local! {
    static LIST_REQUEST: Cell<u64> = const { Cell::new(0) };
    static DETAIL_REQUEST: Cell<u64> = const { Cell::new(0) };
    static TOAST_ID: Cell<u64> = const { Cell::new(0) };
    static TIMERS: RefCell<HashMap<&'static str, TimeoutHandle>> = RefCell::new(HashMap::new());
    /// Messages already read. Their text never changes; flags come from the list.
    static OPENED: RefCell<(HashMap<i64, Opened>, VecDeque<i64>)> = RefCell::new((HashMap::new(), VecDeque::new()));
    static LOADING: RefCell<HashMap<i64, Loading>> = RefCell::new(HashMap::new());
    /// Prefetching runs one message at a time, so it never competes with a click.
    static PREFETCH: RefCell<VecDeque<i64>> = const { RefCell::new(VecDeque::new()) };
    static PREFETCHING: Cell<bool> = const { Cell::new(false) };
}

fn next(counter: &'static std::thread::LocalKey<Cell<u64>>) -> u64 {
    counter.with(|c| {
        c.set(c.get() + 1);
        c.get()
    })
}

fn current(counter: &'static std::thread::LocalKey<Cell<u64>>) -> u64 {
    counter.with(Cell::get)
}

/// Run `f` after `ms`, replacing an earlier timer of the same name.
fn debounce(name: &'static str, ms: u64, f: impl FnOnce() + 'static) {
    TIMERS.with(|timers| {
        if let Some(old) = timers.borrow_mut().remove(name) {
            old.clear();
        }
        if let Ok(handle) = set_timeout_with_handle(f, Duration::from_millis(ms)) {
            timers.borrow_mut().insert(name, handle);
        }
    });
}

fn cancel_timer(name: &'static str) {
    TIMERS.with(|timers| {
        if let Some(old) = timers.borrow_mut().remove(name) {
            old.clear();
        }
    });
}

fn cached(id: i64) -> Option<Opened> {
    OPENED.with(|o| o.borrow().0.get(&id).cloned())
}

fn remember(id: i64, opened: Opened) {
    OPENED.with(|o| {
        let (map, order) = &mut *o.borrow_mut();
        order.retain(|x| *x != id);
        order.push_back(id);
        map.insert(id, opened);
        while order.len() > CACHE_SIZE {
            if let Some(old) = order.pop_front() {
                map.remove(&old);
            }
        }
    });
}

/// Read a message and its conversation, once even when asked for twice at the same time.
fn load(id: i64) -> Loading {
    if let Some(running) = LOADING.with(|l| l.borrow().get(&id).cloned()) {
        return running;
    }
    let future = async move {
        let result = async {
            let detail = api::get_message(id).await?;
            let thread = api::thread_messages(id).await?;
            Ok(Opened { detail, thread })
        }
        .await;
        LOADING.with(|l| l.borrow_mut().remove(&id));
        if let Ok(opened) = &result {
            remember(id, opened.clone());
        }
        result
    }
    .boxed_local()
    .shared();
    LOADING.with(|l| l.borrow_mut().insert(id, future.clone()));
    future
}

/// Make messages ready in the background, newest request first.
fn prefetch(ids: Vec<i64>) {
    PREFETCH.with(|q| {
        let mut queue = q.borrow_mut();
        queue.clear();
        queue.extend(ids.into_iter().filter(|id| cached(*id).is_none()));
    });
    if PREFETCHING.with(Cell::get) {
        return;
    }
    PREFETCHING.with(|p| p.set(true));
    spawn_local(async {
        while let Some(id) = PREFETCH.with(|q| q.borrow_mut().pop_front()) {
            if cached(id).is_none() {
                let _ = load(id).await;
            }
        }
        PREFETCHING.with(|p| p.set(false));
    });
}

/// "Re: subject", unless it already starts so.
fn prefixed(prefix: &str, subject: &str) -> String {
    let lower = subject.to_lowercase();
    if lower.starts_with(&format!("{}:", prefix.to_lowercase())) {
        subject.to_string()
    } else {
        format!("{prefix}: {subject}")
    }
}

/// A sender as a recipient: "Name <address>", without characters that would split it.
fn sender_of(m: &MessageSummary) -> String {
    if !m.from_name.is_empty() && m.from_name != m.from_address {
        format!(
            "{} <{}>",
            m.from_name.replace([',', ';', '<', '>', '"'], " "),
            m.from_address
        )
    } else {
        m.from_address.clone()
    }
}

/// The original message as it is quoted under a reply.
fn quote_of(m: &MessageDetail) -> String {
    let when = dates::long_time(&dates::from_seconds(m.date), &dates::now());
    // Quoted mail is sent on to others: leave the trackers out of it.
    let body = match &m.html {
        Some(html) => crate::privacy::clean_mail(html, true).html,
        None => format!("<p>{}</p>", escape(&m.plain).replace('\n', "<br>")),
    };
    let intro = tf(
        "On {{when}}, {{name}} wrote:",
        &[("when", &when), ("name", &escape(&m.from_name))],
    );
    format!("<p>{intro}</p><blockquote style=\"margin:0 0 0 8px;padding-left:10px;border-left:3px solid #e3e6ea\">{body}</blockquote>")
}

/// A message as editable text for forwarding: who sent it and when, then its text.
fn forwarded_text(m: &MessageDetail) -> String {
    let when = dates::full_date(&dates::from_seconds(m.date));
    let text = if m.plain.trim().is_empty() {
        crate::dom::text_of(m.html.as_deref().unwrap_or_default())
            .trim()
            .to_string()
    } else {
        m.plain.trim().to_string()
    };
    let from = if !m.from_name.is_empty() && m.from_name != m.from_address {
        format!(
            "{} &lt;{}&gt;",
            escape(&m.from_name),
            escape(&m.from_address)
        )
    } else {
        escape(&m.from_address)
    };
    format!(
        "<p>---------- Forwarded message ----------<br>From: {from}<br>Date: {when}<br>Subject: {}<br>To: {}</p>{}",
        escape(&m.subject),
        escape(&m.to),
        paragraphs(&text)
    )
}

#[derive(Clone, Copy)]
pub struct Store {
    /// False until the first load of accounts and folders has finished.
    pub ready: RwSignal<bool>,
    pub accounts: RwSignal<Vec<Account>>,
    pub folders: RwSignal<Vec<Folder>>,
    pub folder_id: RwSignal<Option<i64>>,
    /// "all", "unread", "flagged" or "other" (the mailings of an inbox).
    pub only: RwSignal<&'static str>,
    /// The current list: a folder page or search results.
    pub items: RwSignal<Vec<MessageSummary>>,
    pub pinned: RwSignal<Vec<MessageSummary>>,
    pub has_more: RwSignal<bool>,
    /// The message shown in the reading pane.
    pub message_id: RwSignal<Option<i64>>,
    /// Messages ticked for a bulk action.
    pub selected: RwSignal<Vec<i64>>,
    pub detail: RwSignal<Option<MessageDetail>>,
    pub detail_error: RwSignal<Option<String>>,
    pub thread: RwSignal<Vec<MessageSummary>>,
    pub query: RwSignal<String>,
    pub filters: RwSignal<SearchFilters>,
    /// The open draft, or None when the composer is closed.
    pub draft: RwSignal<Option<Draft>>,
    /// Bumped whenever a different draft is put into the composer, so it starts afresh.
    pub draft_generation: RwSignal<u64>,
    pub drafts: RwSignal<Vec<Draft>>,
    pub dialog: RwSignal<Option<Dialog>>,
    pub welcome: RwSignal<bool>,
    pub source_of: RwSignal<Option<i64>>,
    pub settings_page: RwSignal<&'static str>,
    pub progress: RwSignal<HashMap<i64, Progress>>,
    pub toast: RwSignal<Option<Toast>>,
    pub signatures: RwSignal<Vec<Signature>>,
    pub signature_defaults: RwSignal<Vec<SignatureDefaults>>,
    pub system_font: RwSignal<(String, bool)>,
    pub whats_new: RwSignal<Option<WhatsNew>>,
    pub settings: RwSignal<HashMap<String, String>>,
    pub app_info: RwSignal<Option<AppInfo>>,
}

pub fn use_store() -> Store {
    expect_context::<Store>()
}

impl Store {
    pub fn new() -> Store {
        Store {
            ready: RwSignal::new(false),
            accounts: RwSignal::new(Vec::new()),
            folders: RwSignal::new(Vec::new()),
            folder_id: RwSignal::new(None),
            only: RwSignal::new("all"),
            items: RwSignal::new(Vec::new()),
            pinned: RwSignal::new(Vec::new()),
            has_more: RwSignal::new(false),
            message_id: RwSignal::new(None),
            selected: RwSignal::new(Vec::new()),
            detail: RwSignal::new(None),
            detail_error: RwSignal::new(None),
            thread: RwSignal::new(Vec::new()),
            query: RwSignal::new(String::new()),
            filters: RwSignal::new(SearchFilters::default()),
            draft: RwSignal::new(None),
            draft_generation: RwSignal::new(0),
            drafts: RwSignal::new(Vec::new()),
            dialog: RwSignal::new(None),
            welcome: RwSignal::new(false),
            source_of: RwSignal::new(None),
            settings_page: RwSignal::new("accounts"),
            progress: RwSignal::new(HashMap::new()),
            toast: RwSignal::new(None),
            signatures: RwSignal::new(Vec::new()),
            signature_defaults: RwSignal::new(Vec::new()),
            system_font: RwSignal::new((String::new(), false)),
            whats_new: RwSignal::new(None),
            settings: RwSignal::new(HashMap::new()),
            app_info: RwSignal::new(None),
        }
    }

    // ---------- reading settings ----------

    /// A setting as stored, tracked.
    pub fn setting(&self, key: &str) -> Option<String> {
        self.settings.with(|s| s.get(key).cloned())
    }

    /// True unless the setting is "off".
    pub fn on(&self, key: &str) -> bool {
        self.settings
            .with(|s| s.get(key).map(String::as_str) != Some("off"))
    }

    pub fn untracked_setting(&self, key: &str) -> Option<String> {
        self.settings.with_untracked(|s| s.get(key).cloned())
    }

    /// The folder being shown, which may be "All inboxes".
    pub fn current_folder(&self) -> Option<Folder> {
        let id = self.folder_id.get()?;
        if id == ALL_INBOXES {
            return Some(self.folders.with(|f| all_inboxes(f)));
        }
        self.folders
            .with(|f| f.iter().find(|x| x.id == id).cloned())
    }

    fn current_folder_untracked(&self) -> Option<Folder> {
        untrack(|| self.current_folder())
    }

    pub fn auth_server(&self, account_id: i64) -> Option<String> {
        self.accounts.with(|a| {
            a.iter()
                .find(|x| x.id == account_id)
                .and_then(|x| x.auth_server.clone())
        })
    }

    /// Messages in the order they appear on screen.
    fn visible(&self) -> Vec<MessageSummary> {
        let searching = !self.query.with_untracked(|q| q.trim().is_empty());
        let items = self.items.get_untracked();
        if searching {
            return items;
        }
        let mut out = self.pinned.get_untracked();
        out.extend(items.into_iter().filter(|m| !m.pinned));
        out
    }

    /// The messages an action applies to: the ticked ones, or the open one.
    pub fn targets(&self) -> Vec<i64> {
        let selected = self.selected.get_untracked();
        if !selected.is_empty() {
            return selected;
        }
        self.message_id.get_untracked().into_iter().collect()
    }

    // ---------- start and refresh ----------

    pub fn init(self) {
        crate::tauri::listen::<i64>("mail-changed", move |_| {
            // Sync reports changes in bursts; re-read at most a few times a second.
            debounce("refresh", 250, move || {
                spawn_local(async move { self.refresh().await })
            });
        });
        crate::tauri::listen::<Progress>("sync-progress", move |p| {
            self.progress.update(|all| {
                all.insert(p.account_id, p);
            })
        });
        crate::tauri::listen::<SendFailed>("send-failed", move |f| {
            self.show_toast(
                tf(
                    "\"{{subject}}\" could not be sent and will be retried. {{error}}",
                    &[
                        ("subject", &subject_or_none(&f.subject)),
                        ("error", &f.error),
                    ],
                ),
                None,
                None,
            )
        });
        crate::tauri::listen::<SendFailed>("sent-copy-failed", move |f| {
            self.show_toast(
                tf(
                    "\"{{subject}}\" was sent, but no copy could be saved in Sent. {{error}}",
                    &[
                        ("subject", &subject_or_none(&f.subject)),
                        ("error", &f.error),
                    ],
                ),
                None,
                None,
            )
        });
        spawn_local(async move {
            let info = api::app_info().await.ok();
            if let Some(i) = &info {
                self.system_font
                    .set((i.system_font.clone(), i.system_font_light));
            }
            self.app_info.set(info.clone());
            futures::join!(self.refresh(), self.load_preferences());
            let first_start = self.accounts.with_untracked(Vec::is_empty)
                && self.untracked_setting("onboarded").as_deref() != Some("yes");
            self.ready.set(true);
            self.welcome.set(first_start);
            if !first_start && self.untracked_setting("onboarded").as_deref() != Some("yes") {
                self.set_setting("onboarded", "yes");
            }
            if let Some(version) = info.map(|i| i.version) {
                let seen = self.untracked_setting("seen_version");
                match crate::whats_new::whats_new(&version, seen.as_deref(), first_start) {
                    Some(news) => self.whats_new.set(Some(news)),
                    None if seen.as_deref() != Some(version.as_str()) => {
                        self.set_setting("seen_version", &version)
                    }
                    None => {}
                }
            }
            // The first screen is in the page now: the hidden window can be shown.
            let _ = api::interface_ready().await;
            // Two frames later the first list is on screen; the engine may be timing that.
            request_animation_frame(|| {
                request_animation_frame(|| {
                    spawn_local(async {
                        let _ = api::mark_ready().await;
                    })
                })
            });
        });
    }

    /// Re-read accounts, folders, drafts and the current list after a change.
    pub async fn refresh(self) {
        let (accounts, folders, saved) = futures::join!(
            api::list_accounts(),
            api::list_folders(),
            api::list_drafts()
        );
        let (Ok(accounts), Ok(folders)) = (accounts, folders) else {
            return;
        };
        let current = self.folder_id.get_untracked();
        let kept = match current {
            Some(ALL_INBOXES) => !accounts.is_empty(),
            Some(id) => folders.iter().any(|f| f.id == id),
            None => false,
        };
        let folder_id = if kept {
            current
        } else {
            folders.iter().find(|f| f.role == "inbox").map(|f| f.id)
        };
        let drafts: Vec<Draft> = saved
            .unwrap_or_default()
            .into_iter()
            .filter_map(|d| {
                // An unreadable draft is left out instead of breaking the list.
                let mut draft: Draft = serde_json::from_str(&d.content).ok()?;
                draft.id = Some(d.id);
                draft.account_id = d.account_id;
                draft.updated_at = d.updated_at;
                Some(draft)
            })
            .collect();
        self.accounts.set(accounts);
        self.folders.set(folders);
        self.folder_id.set(folder_id);
        self.drafts.set(drafts);
        self.load_list(true).await;
    }

    pub async fn load_preferences(self) {
        let (signatures, defaults) =
            futures::join!(api::list_signatures(), api::signature_defaults());
        let values =
            futures::future::join_all(SETTING_KEYS.iter().map(|k| api::get_setting(k))).await;
        let mut settings = HashMap::new();
        for (key, value) in SETTING_KEYS.iter().zip(values) {
            if let Ok(Some(value)) = value {
                settings.insert(key.to_string(), value);
            }
        }
        let split =
            self.untracked_setting("focused_inbox") != settings.get("focused_inbox").cloned();
        dates::use_twelve_hour_clock(settings.get("time_format").map(String::as_str) == Some("12"));
        self.signatures.set(signatures.unwrap_or_default());
        self.signature_defaults.set(defaults.unwrap_or_default());
        self.settings.set(settings);
        if split {
            self.load_list(false).await; // the first list was loaded before the preference was known
        }
    }

    pub fn set_setting(self, key: &str, value: &str) {
        let (key, value) = (key.to_string(), value.to_string());
        self.settings.update(|s| {
            s.insert(key.clone(), value.clone());
        });
        if key == "time_format" {
            dates::use_twelve_hour_clock(value == "12");
        }
        spawn_local(async move {
            if let Err(e) = api::set_setting(&key, &value).await {
                self.show_toast(e, None, None);
            }
            // These change what the list shows: read it again so every row is redrawn.
            if key == "focused_inbox" || key == "time_format" {
                self.load_list(true).await;
            }
        });
    }

    /// (Focused / Other split, unread or flagged only) from the list chips.
    fn narrowed(&self) -> (Option<bool>, Option<&'static str>) {
        match self.only.get_untracked() {
            "other" => (Some(false), None),
            only @ ("unread" | "flagged") => (None, Some(only)),
            _ => (None, None),
        }
    }

    /// Load the list for the current folder, tab and search.
    pub async fn load_list(self, keep_length: bool) {
        let request = next(&LIST_REQUEST);
        let query = self.query.get_untracked();
        if !query.trim().is_empty() {
            let items = api::search(&query, &self.filters.get_untracked())
                .await
                .unwrap_or_default();
            if request == current(&LIST_REQUEST) {
                self.items.set(items);
                self.pinned.set(Vec::new());
                self.has_more.set(false);
            }
            return;
        }
        let Some(folder) = self.current_folder_untracked() else {
            self.items.set(Vec::new());
            self.pinned.set(Vec::new());
            self.has_more.set(false);
            return;
        };
        let (focused, only) = self.narrowed();
        let limit = if keep_length {
            PAGE.max(self.items.with_untracked(Vec::len) as u32)
        } else {
            PAGE
        };
        let (items, pinned) = futures::join!(
            api::list_messages(folder.id, focused, limit, 0, only),
            api::list_pinned(folder.id, focused)
        );
        if request != current(&LIST_REQUEST) {
            return;
        }
        let (items, pinned) = (items.unwrap_or_default(), pinned.unwrap_or_default());
        self.has_more.set(items.len() as u32 == limit);
        let top: Vec<i64> = pinned
            .iter()
            .chain(items.iter())
            .take(PREFETCH_TOP)
            .map(|m| m.id)
            .collect();
        self.items.set(items);
        self.pinned.set(pinned);
        prefetch(top);
    }

    pub fn load_more(self) {
        if !self.has_more.get_untracked() || !self.query.with_untracked(|q| q.trim().is_empty()) {
            return;
        }
        let Some(folder) = self.current_folder_untracked() else {
            return;
        };
        // One page at a time: scrolling asks again and again while the page is on its way.
        self.has_more.set(false);
        let request = next(&LIST_REQUEST);
        let (focused, only) = self.narrowed();
        let offset = self.items.with_untracked(Vec::len) as u32;
        spawn_local(async move {
            let Ok(more) = api::list_messages(folder.id, focused, PAGE, offset, only).await else {
                return;
            };
            if request == current(&LIST_REQUEST) {
                self.has_more.set(more.len() as u32 == PAGE);
                self.items.update(|items| items.extend(more));
            }
        });
    }

    fn reload(self, keep_length: bool) {
        spawn_local(async move { self.load_list(keep_length).await });
    }

    // ---------- navigation ----------

    pub fn select_folder(self, folder_id: i64) {
        self.folder_id.set(Some(folder_id));
        self.only.set("all");
        self.close_message();
        self.query.set(String::new());
        self.filters.set(SearchFilters::default());
        self.draft.set(None);
        self.items.set(Vec::new());
        self.pinned.set(Vec::new());
        self.reload(false);
    }

    pub fn close_message(&self) {
        self.message_id.set(None);
        self.selected.set(Vec::new());
        self.detail.set(None);
        self.detail_error.set(None);
        self.thread.set(Vec::new());
    }

    pub fn set_only(self, only: &'static str) {
        self.only.set(only);
        self.items.set(Vec::new());
        self.selected.set(Vec::new());
        self.reload(false);
    }

    pub fn prefetch(self, id: i64) {
        prefetch(vec![id]);
    }

    /// Tick every message in the list on screen, as Select all does in a file manager.
    pub fn select_all(self) {
        let ids: Vec<i64> = self.visible().iter().map(|m| m.id).collect();
        if !ids.is_empty() {
            self.selected.set(ids);
        }
    }

    /// Open a message; `mode` extends the selection instead (Ctrl- or Shift-click).
    pub fn select_message(self, id: i64, mode: SelectMode) {
        match mode {
            SelectMode::Toggle => {
                self.selected.update(|s| {
                    if let Some(at) = s.iter().position(|x| *x == id) {
                        s.remove(at);
                    } else {
                        s.push(id);
                    }
                });
                return;
            }
            SelectMode::Range => {
                let order: Vec<i64> = self.visible().iter().map(|m| m.id).collect();
                let anchor = self.message_id.get_untracked().unwrap_or(id);
                if let (Some(a), Some(b)) = (
                    order.iter().position(|x| *x == anchor),
                    order.iter().position(|x| *x == id),
                ) {
                    let (a, b) = (a.min(b), a.max(b));
                    self.selected.set(order[a..=b].to_vec());
                }
                return;
            }
            SelectMode::Single => {}
        }
        let request = next(&DETAIL_REQUEST);
        let order = self.visible();
        let row = order.iter().find(|m| m.id == id).cloned();
        // A message read before shows at once, with the flags the list has now.
        let ready = cached(id).map(|mut o| {
            if let Some(row) = &row {
                o.detail.summary = row.clone();
            }
            o
        });
        // Moving within a conversation keeps its list on screen while the next message loads.
        let same_thread = self.thread.with_untracked(|t| t.iter().any(|m| m.id == id));
        self.message_id.set(Some(id));
        self.selected.set(vec![id]);
        self.detail_error.set(None);
        self.draft.set(None);
        match &ready {
            Some(o) => {
                self.detail.set(Some(o.detail.clone()));
                self.thread.set(o.thread.clone());
            }
            None => {
                self.detail.set(None);
                if !same_thread {
                    self.thread.set(Vec::new());
                }
            }
        }
        spawn_local(async move {
            match load(id).await {
                Ok(Opened { mut detail, thread }) => {
                    if request != current(&DETAIL_REQUEST) {
                        return;
                    }
                    if let Some(row) = self.visible().into_iter().find(|m| m.id == id) {
                        detail.summary = MessageSummary {
                            preview: detail.summary.preview.clone(),
                            ..row
                        };
                    }
                    let unread = detail.unread;
                    let thread_ids: Vec<i64> =
                        thread.iter().map(|m| m.id).filter(|x| *x != id).collect();
                    self.detail.set(Some(detail));
                    self.thread.set(thread);
                    // The reader usually moves on to the conversation or a neighbour: have those ready.
                    let at = order.iter().position(|m| m.id == id);
                    let mut ahead = thread_ids;
                    if let Some(at) = at {
                        for offset in [at + 1, at + 2] {
                            ahead.extend(order.get(offset).map(|m| m.id));
                        }
                        if at > 0 {
                            ahead.extend(order.get(at - 1).map(|m| m.id));
                        }
                    }
                    prefetch(ahead);
                    if unread {
                        self.set_flags(id, Some(false), None, None);
                    }
                }
                Err(e) => {
                    if request == current(&DETAIL_REQUEST) {
                        self.detail_error.set(Some(e));
                    }
                }
            }
        });
    }

    /// Move to the next (1) or previous (-1) message in the list.
    pub fn step(self, direction: i64) {
        let order = self.visible();
        let at = self
            .message_id
            .get_untracked()
            .and_then(|id| order.iter().position(|m| m.id == id));
        let next = match at {
            None => order.first(),
            Some(at) => usize::try_from(at as i64 + direction)
                .ok()
                .and_then(|i| order.get(i)),
        };
        if let Some(next) = next {
            self.select_message(next.id, SelectMode::Single);
        }
    }

    pub fn set_query(self, query: String) {
        let was_searching = !self.query.with_untracked(|q| q.trim().is_empty());
        let empty = query.trim().is_empty();
        self.query.set(query);
        cancel_timer("search");
        if empty {
            if was_searching {
                self.filters.set(SearchFilters::default());
                self.close_message();
                self.items.set(Vec::new());
                self.pinned.set(Vec::new());
                self.reload(false);
            }
            return;
        }
        debounce("search", 150, move || self.reload(false));
    }

    pub fn set_filters(self, change: impl FnOnce(&mut SearchFilters)) {
        self.filters.update(change);
        self.reload(false);
    }

    pub fn search_server(self) {
        let (query, account) = (
            self.query.get_untracked(),
            self.filters.with_untracked(|f| f.account_id),
        );
        self.show_toast(t("Searching the mail server…"), None, None);
        spawn_local(async move {
            match api::search_server(&query, account).await {
                Ok(0) => self.show_toast(t("The server found nothing more."), None, None),
                Ok(n) => self.show_toast(
                    count(
                        n as usize,
                        "1 more message downloaded from the server.",
                        "{{count}} more messages downloaded from the server.",
                    ),
                    None,
                    None,
                ),
                Err(e) => return self.show_toast(e, None, None),
            }
            self.load_list(false).await;
        });
    }

    // ---------- changing messages ----------

    /// Apply a change to one message everywhere it is shown.
    fn patch(&self, id: i64, change: impl Fn(&mut MessageSummary)) {
        let apply = |list: &mut Vec<MessageSummary>| {
            list.iter_mut().filter(|m| m.id == id).for_each(&change)
        };
        self.items.update(apply);
        self.pinned.update(apply);
        self.detail.update(|d| {
            if let Some(d) = d.as_mut().filter(|d| d.id == id) {
                change(&mut d.summary);
            }
        });
    }

    pub fn set_flags(
        self,
        id: i64,
        unread: Option<bool>,
        flagged: Option<bool>,
        pinned: Option<bool>,
    ) {
        // Show the change at once; the engine confirms with a refresh.
        self.patch(id, |m| {
            if let Some(v) = unread {
                m.unread = v;
            }
            if let Some(v) = flagged {
                m.flagged = v;
            }
            if let Some(v) = pinned {
                m.pinned = v;
            }
        });
        spawn_local(async move {
            if api::set_flags(id, unread, flagged, pinned).await.is_err() {
                self.refresh().await;
            }
        });
    }

    /// After messages leave the list, open the one that followed them.
    fn leave(&self, ids: &[i64]) {
        let open = self.message_id.get_untracked();
        let order = self.visible();
        self.selected.update(|s| s.retain(|x| !ids.contains(x)));
        self.items.update(|l| l.retain(|m| !ids.contains(&m.id)));
        self.pinned.update(|l| l.retain(|m| !ids.contains(&m.id)));
        let Some(open) = open.filter(|o| ids.contains(o)) else {
            return;
        };
        let from = order.iter().position(|m| m.id == open).unwrap_or(0);
        let next = order[from + 1..]
            .iter()
            .find(|m| !ids.contains(&m.id))
            .or_else(|| order[..from].iter().rev().find(|m| !ids.contains(&m.id)));
        match next {
            Some(next) => self.select_message(next.id, SelectMode::Single),
            None => {
                self.message_id.set(None);
                self.detail.set(None);
                self.thread.set(Vec::new());
            }
        }
    }

    /// Run a move-like action, then offer Undo.
    fn moved(
        self,
        ids: Vec<i64>,
        what: &'static str,
        run: impl std::future::Future<Output = Result<Vec<i64>, String>> + 'static,
    ) {
        if ids.is_empty() {
            return;
        }
        self.leave(&ids);
        spawn_local(async move {
            match run.await {
                Ok(ops) => {
                    let undo = (!ops.is_empty()).then(|| {
                        let ops = ops.clone();
                        let action: Action = Arc::new(move || {
                            let ops = ops.clone();
                            spawn_local(async move {
                                let undone = api::undo_moves(&ops).await.unwrap_or(0) as usize;
                                self.show_toast(
                                    if undone == ops.len() { t("Undone") } else { t("Too late to undo: the change has already reached the mail server.") },
                                    None,
                                    None,
                                );
                                self.refresh().await;
                            });
                        });
                        (t("Undo"), action)
                    });
                    let text = match what {
                        "archived" => count(
                            ids.len(),
                            "1 message archived",
                            "{{count}} messages archived",
                        ),
                        "deleted" => {
                            count(ids.len(), "1 message deleted", "{{count}} messages deleted")
                        }
                        _ => count(ids.len(), "1 message moved", "{{count}} messages moved"),
                    };
                    self.show_toast(text, undo, None);
                }
                Err(e) => {
                    self.show_toast(e, None, None);
                    self.refresh().await;
                }
            }
        });
    }

    pub fn move_messages(self, ids: Vec<i64>, target: MoveTarget) {
        let what = if target == MoveTarget::Role("archive") {
            "archived"
        } else {
            "moved"
        };
        let list = ids.clone();
        self.moved(ids, what, async move {
            api::move_messages(&list, &target).await
        });
    }

    pub fn delete_messages(self, ids: Vec<i64>) {
        let list = ids.clone();
        self.moved(
            ids,
            "deleted",
            async move { api::delete_messages(&list).await },
        );
    }

    pub fn sweep(self, id: i64) {
        let sender = self
            .items
            .with_untracked(|i| {
                i.iter()
                    .find(|m| m.id == id)
                    .map(|m| m.from_address.clone())
            })
            .or_else(|| {
                self.detail
                    .with_untracked(|d| d.as_ref().map(|d| d.from_address.clone()))
            });
        let mut ids: Vec<i64> = self
            .visible()
            .iter()
            .filter(|m| Some(&m.from_address) == sender.as_ref())
            .map(|m| m.id)
            .collect();
        if ids.is_empty() {
            ids.push(id);
        }
        self.moved(ids, "deleted", async move { api::sweep(id).await });
    }

    pub fn set_categories(self, id: i64, categories: Vec<String>) {
        let list = categories.clone();
        self.patch(id, move |m| m.categories = list.clone());
        spawn_local(async move {
            let _ = api::set_categories(id, &categories).await;
        });
    }

    pub fn snooze(self, id: i64, until: Option<i64>) {
        spawn_local(async move {
            if let Err(e) = api::snooze(id, until).await {
                return self.show_toast(e, None, None);
            }
            if until.is_some() {
                self.leave(&[id]);
                let action: Action = Arc::new(move || {
                    spawn_local(async move {
                        let _ = api::snooze(id, None).await;
                        self.refresh().await;
                    })
                });
                self.show_toast(
                    t("Snoozed. It returns to the top of the folder, unread."),
                    Some((t("Undo"), action)),
                    None,
                );
            }
        });
    }

    pub fn set_sender_focus(self, id: i64, focused: bool) {
        spawn_local(async move {
            match api::set_sender_focus(id, focused).await {
                Ok(()) => self.show_toast(
                    if focused {
                        t("Mail from this sender now goes to Focused.")
                    } else {
                        t("Mail from this sender now goes to Other.")
                    },
                    None,
                    None,
                ),
                Err(e) => self.show_toast(e, None, None),
            }
            self.refresh().await;
        });
    }

    /// Send this sender's mail (or their whole domain's) to Junk from now on.
    pub fn block_sender(self, id: i64, whole_domain: bool) {
        let m = self
            .items
            .with_untracked(|i| i.iter().find(|x| x.id == id).cloned())
            .or_else(|| {
                self.detail
                    .with_untracked(|d| d.as_ref().map(|d| d.summary.clone()))
            });
        let Some(m) = m else { return };
        let domain = crate::brands::domain_of(&m.from_address);
        let who = if whole_domain {
            tf("everyone at {{domain}}", &[("domain", &domain)])
        } else {
            m.from_address.clone()
        };
        let host_of = |x: &MessageSummary| crate::brands::domain_of(&x.from_address);
        let covered = |x: &MessageSummary| {
            if whole_domain {
                host_of(x) == domain || host_of(x).ends_with(&format!(".{domain}"))
            } else {
                x.from_address.eq_ignore_ascii_case(&m.from_address)
            }
        };
        let in_inbox = self
            .folders
            .with_untracked(|f| f.iter().any(|x| x.id == m.folder_id && x.role == "inbox"));
        if in_inbox {
            let leaving: Vec<i64> = self
                .visible()
                .iter()
                .filter(|x| covered(x))
                .map(|x| x.id)
                .collect();
            self.leave(&leaving);
        }
        spawn_local(async move {
            match api::block_sender(id, whole_domain).await {
                Ok(ops) => {
                    self.load_preferences().await;
                    self.refresh().await;
                    let undo = (!ops.is_empty()).then(|| {
                        let action: Action = Arc::new(move || {
                            let ops = ops.clone();
                            spawn_local(async move {
                                let _ = api::undo_moves(&ops).await;
                                self.refresh().await;
                            })
                        });
                        (t("Undo move"), action)
                    });
                    self.show_toast(tf("Blocked {{who}}. Their mail now goes to Junk. Unblock in Settings, Privacy.", &[("who", &who)]), undo, None);
                }
                Err(e) => {
                    self.show_toast(e, None, None);
                    self.refresh().await;
                }
            }
        });
    }

    // ---------- writing ----------

    /// Open the composer, from the folder's account (or the first one).
    pub fn compose(self, seed: Draft) {
        let folder_account = self
            .current_folder_untracked()
            .map(|f| f.account_id)
            .filter(|id| *id != 0);
        let account_id = if seed.account_id != 0 {
            Some(seed.account_id)
        } else {
            folder_account.or_else(|| self.accounts.with_untracked(|a| a.first().map(|a| a.id)))
        };
        let Some(account_id) = account_id else {
            self.dialog.set(Some(Dialog::AddAccount));
            return;
        };
        self.draft_generation.update(|g| *g += 1);
        self.draft.set(Some(Draft { account_id, ..seed }));
    }

    /// Open a link from mail: `mailto:` in the composer, web addresses in the browser.
    pub fn open_link(self, url: String) {
        let Some(mail) = crate::mailto::parse_mailto(&url) else {
            spawn_local(async move {
                if let Err(e) = api::open_link(&url).await {
                    self.show_toast(e, None, None);
                }
            });
            return;
        };
        // Write from the account the link arrived in.
        let account_id = self
            .detail
            .with_untracked(|d| d.as_ref().map(|d| d.account_id))
            .unwrap_or(0);
        self.compose(Draft {
            to: mail.to,
            cc: mail.cc,
            subject: mail.subject,
            html: paragraphs(&mail.body),
            account_id,
            ..Default::default()
        });
    }

    /// The composer on a reply or forward of the open message; `html` is text already typed.
    pub fn reply(self, kind: ReplyKind, html: String) {
        let Some(m) = self.detail.get_untracked() else {
            return;
        };
        let own = self
            .accounts
            .with_untracked(|a| {
                a.iter()
                    .find(|x| x.id == m.account_id)
                    .map(|x| x.address.to_lowercase())
            })
            .unwrap_or_default();
        let not_me = |list: &str| {
            list.split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty() && !x.to_lowercase().contains(&own))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let sender = sender_of(&m);
        let references = [m.references.clone(), m.message_id_header.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let threading = (
            m.message_id_header.clone(),
            (!references.is_empty()).then_some(references),
        );
        let base = Draft {
            account_id: m.account_id,
            is_reply: true,
            html: html.clone(),
            ..Default::default()
        };
        let draft = match kind {
            ReplyKind::Forward => {
                // The forwarded text is editable, and the original's attachments go along unless removed.
                let items: Vec<ForwardItem> = m
                    .attachments
                    .iter()
                    .enumerate()
                    .map(|(index, a)| ForwardItem {
                        index,
                        name: a.name.clone(),
                        size: a.size,
                    })
                    .collect();
                Draft {
                    html: format!(
                        "{}{}",
                        if html.is_empty() {
                            "<p></p>".to_string()
                        } else {
                            html
                        },
                        forwarded_text(&m)
                    ),
                    subject: prefixed("Fw", &m.subject),
                    forwarded: (!items.is_empty()).then(|| Forwarded {
                        message_id: m.id,
                        items,
                    }),
                    ..base
                }
            }
            ReplyKind::Reply => Draft {
                to: sender,
                subject: prefixed("Re", &m.subject),
                quote: quote_of(&m),
                in_reply_to: threading.0,
                references: threading.1,
                ..base
            },
            ReplyKind::ReplyAll => {
                let to = [sender, not_me(&m.to_addresses)]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                Draft {
                    to,
                    cc: not_me(&m.cc_addresses),
                    subject: prefixed("Re", &m.subject),
                    quote: quote_of(&m),
                    in_reply_to: threading.0,
                    references: threading.1,
                    ..base
                }
            }
        };
        self.compose(draft);
    }

    /// Send a short reply to the open message straight from the reading pane.
    pub async fn quick_reply(self, text: String) -> Result<(), String> {
        let Some(m) = self.detail.get_untracked() else {
            return Ok(());
        };
        if text.trim().is_empty() {
            return Ok(());
        }
        let references = [m.references.clone(), m.message_id_header.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let draft = Draft {
            account_id: m.account_id,
            to: sender_of(&m),
            subject: prefixed("Re", &m.subject),
            html: paragraphs(text.trim()),
            quote: quote_of(&m),
            in_reply_to: m.message_id_header.clone(),
            references: (!references.is_empty()).then_some(references),
            is_reply: true,
            ..Default::default()
        };
        // The account's usual signature for replies goes along, as it would from the composer.
        let reply_id = self.signature_defaults.with_untracked(|d| {
            d.iter()
                .find(|x| x.account_id == m.account_id)
                .and_then(|x| x.reply_id)
        });
        let signature = self
            .signatures
            .with_untracked(|s| s.iter().find(|x| Some(x.id) == reply_id).cloned());
        self.send(draft, signature, None).await
    }

    pub fn close_compose(self) {
        self.draft.set(None);
    }

    /// Keep a draft on this computer. Returns its id.
    pub async fn save_draft(self, draft: Draft) -> Result<i64, String> {
        let content = serde_json::to_string(&Draft {
            id: None,
            message_id: None,
            ..draft.clone()
        })
        .map_err(|e| e.to_string())?;
        let saved = api::save_draft(
            draft.id,
            draft.account_id,
            &content,
            draft.message_id.as_deref(),
        )
        .await?;
        self.drafts.update(|list| {
            list.retain(|d| d.id != Some(saved));
            list.insert(
                0,
                Draft {
                    id: Some(saved),
                    updated_at: now_seconds(),
                    ..draft
                },
            );
        });
        Ok(saved)
    }

    pub fn delete_draft(self, id: i64) {
        self.drafts.update(|list| list.retain(|d| d.id != Some(id)));
        spawn_local(async move {
            let _ = api::delete_draft(id).await;
        });
    }

    pub fn open_draft(self, id: i64) {
        if let Some(draft) = self
            .drafts
            .with_untracked(|d| d.iter().find(|x| x.id == Some(id)).cloned())
        {
            self.close_message();
            self.draft_generation.update(|g| *g += 1);
            self.draft.set(Some(draft));
        }
    }

    /// Continue writing the open message, which is a draft on the server.
    pub fn edit_draft(self) {
        let Some(m) = self.detail.get_untracked() else {
            return;
        };
        self.compose(Draft {
            account_id: m.account_id,
            to: m.to_addresses.clone(),
            cc: m.cc_addresses.clone(),
            subject: m.subject.clone(),
            html: m
                .html
                .clone()
                .unwrap_or_else(|| format!("<p>{}</p>", escape(&m.plain).replace('\n', "<br>"))),
            // Saving replaces the copy on the server; one with attachments is kept as it is.
            message_id: if m.attachments.is_empty() {
                m.message_id_header.clone()
            } else {
                None
            },
            ..Default::default()
        });
    }

    /// Queue the draft. `send_at` (Unix seconds) schedules it; otherwise it leaves after the undo delay.
    pub async fn send(
        self,
        draft: Draft,
        signature: Option<Signature>,
        send_at: Option<i64>,
    ) -> Result<(), String> {
        let delay: i64 = self
            .untracked_setting("undo_seconds")
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let at = send_at.unwrap_or(now_seconds() + delay);
        // A signature picture travels inside the message, so it shows without "load images".
        let picture = signature
            .as_ref()
            .is_some_and(crate::signature::has_picture);
        let signed = signature.as_ref().map(|s| {
            crate::signature::signature_html(
                s,
                picture
                    .then(|| format!("cid:{}", crate::signature::SIGNATURE_CID))
                    .as_deref(),
            )
        });
        let mut html = draft.html.clone();
        if let Some(signed) = signed.filter(|s| !s.is_empty()) {
            html.push_str(&format!("<br><div>{signed}</div>"));
        }
        if !draft.quote.is_empty() {
            html.push_str(&format!("<br>{}", draft.quote));
        }
        let outgoing = Outgoing {
            account_id: draft.account_id,
            to: draft.to.clone(),
            cc: draft.cc.clone(),
            bcc: draft.bcc.clone(),
            subject: draft.subject.clone(),
            html,
            in_reply_to: draft.in_reply_to.clone(),
            references: draft.references.clone(),
            attachments: draft.attachments.clone(),
            forwarded: draft
                .forwarded
                .as_ref()
                .filter(|f| !f.items.is_empty())
                .map(|f| ForwardedFiles {
                    message_id: f.message_id,
                    indexes: f.items.iter().map(|i| i.index).collect(),
                }),
            inline_images: match (&signature, picture) {
                (Some(s), true) => vec![InlineImage {
                    cid: crate::signature::SIGNATURE_CID.into(),
                    data_url: s.image.clone(),
                }],
                _ => Vec::new(),
            },
            send_at: at,
        };
        let id = api::send_message(&outgoing).await?;
        self.draft.set(None);
        if let Some(draft_id) = draft.id {
            self.delete_draft(draft_id);
        }
        let action: Action = Arc::new(move || {
            let draft = draft.clone();
            spawn_local(async move {
                if !api::cancel_send(id).await.unwrap_or(false) {
                    return self.show_toast(
                        t("Too late: the message has already been sent."),
                        None,
                        None,
                    );
                }
                // Back to a draft: save it again so it is not lost if the composer is closed.
                let again = Draft { id: None, ..draft };
                if let Ok(saved) = self.save_draft(again.clone()).await {
                    self.draft_generation.update(|g| *g += 1);
                    self.draft.set(Some(Draft {
                        id: Some(saved),
                        ..again
                    }));
                }
            });
        });
        let label = if send_at.is_some() {
            t("Cancel")
        } else {
            t("Undo")
        };
        let text = match send_at {
            Some(when) => tf(
                "Scheduled for {{when}}. emails must be running then.",
                &[(
                    "when",
                    &dates::long_time(&dates::from_seconds(when), &dates::now()),
                )],
            ),
            None if delay > 0 => tf(
                "Sending in {{count}} seconds",
                &[("count", &delay.to_string())],
            ),
            None => t("Sending…"),
        };
        let countdown = (send_at.is_none() && delay > 0).then_some(at as f64 * 1000.0);
        self.show_toast(text, Some((label, action)), countdown);
        Ok(())
    }

    /// Ask the sender of the open mailing to stop writing.
    pub async fn unsubscribe(self) {
        let Some(m) = self.detail.get_untracked() else {
            return;
        };
        match api::unsubscribe(m.id).await {
            Ok(done) => self.show_toast(
                match done.as_str() {
                    "posted" => tf(
                        "Unsubscribe request sent to {{name}}.",
                        &[("name", &m.from_name)],
                    ),
                    "mailed" => tf(
                        "An unsubscribe message is on its way to {{name}}.",
                        &[("name", &m.from_name)],
                    ),
                    _ => t("The sender's unsubscribe page is open in your browser."),
                },
                None,
                None,
            ),
            Err(e) => self.show_toast(e, None, None),
        }
    }

    // ---------- folders and sync ----------

    pub fn toggle_favorite(self, folder: Folder) {
        let favorite = !folder.favorite;
        self.folders.update(|f| {
            f.iter_mut()
                .filter(|x| x.id == folder.id)
                .for_each(|x| x.favorite = favorite)
        });
        spawn_local(async move {
            if let Err(e) = api::set_favorite(folder.id, favorite).await {
                self.show_toast(e, None, None);
                self.refresh().await;
            }
        });
    }

    pub fn mark_folder_read(self, folder: Folder, name: String) {
        spawn_local(async move {
            match api::mark_folder_read(folder.id).await {
                Ok(()) => {
                    self.show_toast(
                        tf(
                            "Everything in {{name}} is marked as read.",
                            &[("name", &name)],
                        ),
                        None,
                        None,
                    );
                    self.refresh().await;
                }
                Err(e) => self.show_toast(e, None, None),
            }
        });
    }

    pub fn sync_now(self) {
        spawn_local(async move {
            if let Err(e) = api::sync_now().await {
                self.show_toast(e, None, None);
            }
        });
    }

    // ---------- dialogs and notices ----------

    pub fn open_dialog(self, dialog: Option<Dialog>, page: Option<&'static str>) {
        if let Some(page) = page {
            self.settings_page.set(page);
        }
        self.dialog.set(dialog);
    }

    pub fn set_welcome(self, on: bool) {
        self.welcome.set(on);
        self.dialog.set(None);
    }

    pub fn show_toast(self, text: String, action: Option<(String, Action)>, sends_at: Option<f64>) {
        let id = next(&TOAST_ID);
        self.toast.set(Some(Toast {
            id,
            text,
            action: action.clone(),
            sends_at,
        }));
        let delay = self
            .untracked_setting("undo_seconds")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(10)
            * 1000;
        let ms = if action.is_some() {
            TOAST_MS.max(delay)
        } else {
            TOAST_MS
        };
        debounce("toast", ms, move || {
            if self.toast.with_untracked(|t| t.as_ref().map(|t| t.id)) == Some(id) {
                self.toast.set(None);
            }
        });
    }

    pub fn dismiss_toast(self) {
        cancel_timer("toast");
        self.toast.set(None);
    }

    pub fn dismiss_whats_new(self) {
        if let Some(news) = self.whats_new.get_untracked() {
            self.whats_new.set(None);
            self.set_setting("seen_version", &news.version);
        }
    }

    pub fn toast_error(self, result: Result<(), String>) {
        if let Err(e) = result {
            self.show_toast(e, None, None);
        }
    }
}

/// "All inboxes" as a folder of its own.
pub fn all_inboxes(folders: &[Folder]) -> Folder {
    let unread = folders
        .iter()
        .filter(|f| f.role == "inbox")
        .map(|f| f.unread)
        .sum();
    Folder {
        id: ALL_INBOXES,
        account_id: 0,
        name: "All inboxes".into(),
        role: "inbox".into(),
        favorite: true,
        unread,
    }
}

pub fn subject_or_none(subject: &str) -> String {
    if subject.is_empty() {
        t("(no subject)")
    } else {
        subject.to_string()
    }
}
