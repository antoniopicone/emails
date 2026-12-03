//! The window: three panes, the dialogs above them, and the keyboard shortcuts.

use leptos::ev;
use leptos::prelude::*;

use crate::add_account::AddAccount;
use crate::components::{modifier, typing, Button, IconButton};
use crate::folder_pane::FolderPane;
use crate::i18n::{t, tf};
use crate::icons;
use crate::message_list::MessageList;
use crate::model::MoveTarget;
use crate::onboarding::Onboarding;
use crate::reading_pane::ReadingPane;
use crate::settings::Settings;
use crate::store::{use_store, Dialog, ReplyKind, Store};

/// Where the source code lives.
pub const REPOSITORY: &str = "https://github.com/antoniopicone/emails";

/// The CSS font list for a choice; `desktop` is the desktop's own font name, when known.
pub fn font_stack(choice: &str, desktop: &str) -> String {
    match choice {
        "nunito" => "\"Nunito Variable\", system-ui, sans-serif".into(),
        "system" if !desktop.is_empty() => format!("\"{desktop}\", system-ui, sans-serif"),
        "system" => "system-ui, sans-serif".into(),
        _ => "\"Inter Variable\", system-ui, sans-serif".into(),
    }
}

/// True when the window is drawn dark: chosen so, or following a dark desktop.
pub fn dark_theme(theme: Option<&str>) -> bool {
    match theme {
        Some("dark") => true,
        Some("light") => false,
        _ => web_sys::window()
            .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
            .is_some_and(|m| m.matches()),
    }
}

/// Invisible drag strip in the gap between two panes.
#[component]
fn Resizer(value: RwSignal<i32>, min: i32, max: i32, label: String) -> impl IntoView {
    let dragging: RwSignal<Option<(i32, i32)>> = RwSignal::new(None);
    let up = window_event_listener(ev::pointerup, move |_| dragging.set(None));
    let movement = window_event_listener(ev::pointermove, move |e| {
        if let Some((start_x, start_value)) = dragging.get_untracked() {
            value.set((start_value + e.client_x() - start_x).clamp(min, max));
        }
    });
    on_cleanup(move || {
        up.remove();
        movement.remove();
    });
    view! {
        <div
            role="separator"
            aria-orientation="vertical"
            aria-label=label
            aria-valuenow=move || value.get()
            aria-valuemin=min
            aria-valuemax=max
            tabindex="0"
            class="resizer"
            on:pointerdown=move |e: ev::PointerEvent| {
                e.prevent_default();
                dragging.set(Some((e.client_x(), value.get_untracked())));
            }
            on:keydown=move |e: ev::KeyboardEvent| match e.key().as_str() {
                "ArrowLeft" => value.update(|v| *v = (*v - 16).clamp(min, max)),
                "ArrowRight" => value.update(|v| *v = (*v + 16).clamp(min, max)),
                _ => {}
            }
        ></div>
    }
}

/// Keyboard shortcuts, following Outlook's.
fn on_shortcut(store: Store, e: &web_sys::KeyboardEvent) {
    if store.dialog.get_untracked().is_some()
        || store.welcome.get_untracked()
        || store.whats_new.with_untracked(Option::is_some)
    {
        return;
    }
    let key = e.key().to_lowercase();
    let plain = !e.ctrl_key() && !e.alt_key() && !e.meta_key();
    if modifier(e) && key == "n" {
        e.prevent_default();
        return store.compose(Default::default());
    }
    // F9 as in Outlook, F5 as in most other apps. Neither types anything.
    if matches!(e.key().as_str(), "F9" | "F5") && plain && !e.shift_key() {
        e.prevent_default();
        return store.sync_now();
    }
    if typing(e.target()) || store.draft.with_untracked(Option::is_some) {
        return;
    }
    // Select all picks the messages, not the text of the page. Option (Alt) works too,
    // for keyboards where it sits where Ctrl is expected.
    if key == "a" && !e.shift_key() && (modifier(e) || e.alt_key()) {
        e.prevent_default();
        return store.select_all();
    }
    let ids = store.targets();
    let open = store.detail.get_untracked();
    if modifier(e) {
        match key.as_str() {
            "r" if e.shift_key() => store.reply(ReplyKind::ReplyAll, String::new()),
            "r" => store.reply(ReplyKind::Reply, String::new()),
            "f" => store.reply(ReplyKind::Forward, String::new()),
            "z" => {
                if let Some((_, run)) = store
                    .toast
                    .with_untracked(|t| t.as_ref().and_then(|t| t.action.clone()))
                {
                    run();
                }
            }
            "u" => ids
                .iter()
                .for_each(|id| store.set_flags(*id, Some(true), None, None)),
            "q" if !crate::components::is_mac() => ids
                .iter()
                .for_each(|id| store.set_flags(*id, Some(false), None, None)),
            _ => return,
        }
        return e.prevent_default();
    }
    if !plain {
        return;
    }
    match e.key().as_str() {
        "Delete" if !ids.is_empty() => store.delete_messages(ids),
        "Backspace" if !ids.is_empty() => store.move_messages(ids, MoveTarget::Role("archive")),
        "Insert" => match open {
            Some(m) => store.set_flags(m.id, None, Some(!m.flagged), None),
            None => return,
        },
        "ArrowDown" => store.step(1),
        "ArrowUp" => store.step(-1),
        _ => return,
    }
    e.prevent_default();
}

#[component]
fn ToastBar() -> impl IntoView {
    let store = use_store();
    let tick = RwSignal::new(0u32);
    // Counts down while a "Sending in…" toast is shown.
    let timer = set_interval_with_handle(
        move || tick.update(|n| *n = n.wrapping_add(1)),
        std::time::Duration::from_millis(250),
    )
    .ok();
    on_cleanup(move || {
        if let Some(t) = timer {
            t.clear();
        }
    });
    let left = move || {
        let _ = tick.get();
        store
            .toast
            .with(|t| t.as_ref().and_then(|t| t.sends_at))
            .map(|at| ((at - js_sys::Date::now()) / 1000.0).ceil().max(0.0) as i64)
    };
    // Once the countdown ends the message is on its way and can no longer be taken back.
    Effect::new(move |done: Option<bool>| {
        let zero = left() == Some(0);
        if zero && done != Some(true) {
            let id = store.toast.with_untracked(|t| t.as_ref().map(|t| t.id));
            let _ = set_timeout_with_handle(
                move || {
                    if store.toast.with_untracked(|t| t.as_ref().map(|t| t.id)) == id {
                        store.dismiss_toast();
                    }
                },
                std::time::Duration::from_millis(1500),
            );
        }
        zero
    });
    move || {
        store.toast.get().map(|toast| {
            let text = move || match left() {
                None => toast.text.clone(),
                Some(0) => t("Sending…"),
                Some(1) => tf("Sending in {{count}} second", &[("count", "1")]),
                Some(n) => tf("Sending in {{count}} seconds", &[("count", &n.to_string())]),
            };
            let action = toast.action.clone();
            view! {
                <div class="toast-wrap">
                    <div role="status" class="toast">
                        <span class="selectable tabular">{text}</span>
                        {move || {
                            let action = action.clone().filter(|_| left() != Some(0));
                            action.map(|(label, run)| view! {
                                <button type="button" class="toast-action" on:click=move |_| {
                                    store.dismiss_toast();
                                    run();
                                }>{label}</button>
                            })
                        }}
                        <button type="button" class="toast-close" aria-label=t("Dismiss") on:click=move |_| store.dismiss_toast()>"✕"</button>
                    </div>
                </div>
            }
        })
    }
}

/// In front of the window after an update: what is new, until it is closed.
#[component]
fn WhatsNewDialog() -> impl IntoView {
    let store = use_store();
    let handle = window_event_listener(ev::keydown, move |e| {
        if e.key() == "Escape" && store.whats_new.with_untracked(Option::is_some) {
            store.dismiss_whats_new();
        }
    });
    on_cleanup(move || handle.remove());
    move || {
        store.whats_new.get().map(|news| {
            view! {
                <div class="overlay" on:mousedown=move |e: ev::MouseEvent| if e.target() == e.current_target() { store.dismiss_whats_new() }>
                    <div role="dialog" aria-modal="true" aria-labelledby="whats-new-title" class="dialog narrow-dialog">
                        <div class="dialog-head">
                            <h2 id="whats-new-title" class="dialog-title">{tf("What is new in emails {{version}}", &[("version", &news.version)])}</h2>
                            <p class="faint">{t("emails was updated.")}</p>
                        </div>
                        <ul class="selectable changes">{news.changes.iter().map(|c| view! { <li>{c.clone()}</li> }).collect_view()}</ul>
                        <div class="dialog-foot">
                            <button type="button" class="link-btn" on:click=move |_| store.open_link(format!("{REPOSITORY}/blob/main/CHANGELOG.md"))>{t("See all changes")}</button>
                            <Button primary=true autofocus=true class="push" on_click=Callback::new(move |_| store.dismiss_whats_new())>{t("Got it")}</Button>
                        </div>
                    </div>
                </div>
            }
        })
    }
}

/// A message as it arrived: its headers, or the whole raw text.
#[component]
fn SourceView(id: i64) -> impl IntoView {
    let store = use_store();
    let source: RwSignal<Option<String>> = RwSignal::new(None);
    let error = RwSignal::new(String::new());
    let headers_only = RwSignal::new(true);
    leptos::task::spawn_local(async move {
        match crate::api::message_source(id).await {
            Ok(text) => source.set(Some(text)),
            Err(e) => error.set(e),
        }
    });
    let close = move || store.source_of.set(None);
    // Headers end at the first empty line.
    let shown = move || {
        source.with(|s| {
            let s = s.as_deref().unwrap_or_default();
            let end = s.find("\r\n\r\n").or_else(|| s.find("\n\n"));
            match (headers_only.get(), end) {
                (true, Some(end)) if end > 0 => s[..end].to_string(),
                _ => s.to_string(),
            }
        })
    };
    let tab = move |headers: bool, name: String| {
        view! {
            <button type="button" aria-pressed=move || (headers_only.get() == headers).to_string() class=move || if headers_only.get() == headers { "list-chip on" } else { "list-chip" } on:click=move |_| headers_only.set(headers)>
                {name}
            </button>
        }
    };
    view! {
        <div class="overlay" on:mousedown=move |e: ev::MouseEvent| if e.target() == e.current_target() { close() }>
            <div role="dialog" aria-modal="true" aria-label=t("Message source") class="dialog source-dialog" on:keydown=move |e: ev::KeyboardEvent| if e.key() == "Escape" { close() }>
                <div class="dialog-bar">
                    <span class="big">{t("Message source")}</span>
                    {tab(true, t("Headers"))}
                    {tab(false, t("Full source"))}
                    <Button class="small-btn push" on_click=Callback::new(move |_| {
                        let text = shown();
                        let clipboard = web_sys::window().map(|w| w.navigator().clipboard());
                        leptos::task::spawn_local(async move {
                            let copied = match clipboard {
                                Some(c) => wasm_bindgen_futures::JsFuture::from(c.write_text(&text)).await.is_ok(),
                                None => false,
                            };
                            store.show_toast(if copied { t("Copied") } else { t("Could not copy. Select the text and copy it.") }, None, None);
                        });
                    })>
                        {t("Copy")}
                    </Button>
                    <IconButton label=t("Close") icon=icons::X size=20 on_click=move |_| close() />
                </div>
                {move || {
                    if !error.with(String::is_empty) {
                        view! { <p class="selectable form-error pad" role="alert">{error.get()}</p> }.into_any()
                    } else if source.with(Option::is_none) {
                        view! { <p class="muted pad">{t("Fetching the message from the server…")}</p> }.into_any()
                    } else {
                        view! { <pre class="selectable source" tabindex="0">{shown}</pre> }.into_any()
                    }
                }}
            </div>
        </div>
    }
}

#[component]
pub fn App() -> impl IntoView {
    let store = use_store();
    let keys = window_event_listener(ev::keydown, move |e| on_shortcut(store, &e));
    on_cleanup(move || keys.remove());

    // Font, text size, theme and density are variables and attributes the stylesheet reads.
    Effect::new(move |_| {
        let Some(root) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
        else {
            return;
        };
        let font = store.setting("font").unwrap_or_default();
        let (system, light) = store.system_font.get();
        let size: u32 = store
            .setting("text_size")
            .and_then(|v| v.parse().ok())
            .unwrap_or(15)
            .clamp(10, 30);
        let theme = store.setting("theme").unwrap_or_else(|| "system".into());
        let density = store.setting("density").unwrap_or_else(|| "cozy".into());
        let style = format!(
            "--font-sans:{};--body-weight:{};--text-size:{size}px;font-size:{}px",
            font_stack(&font, &system),
            if font == "system" && light { 300 } else { 400 },
            size + 2
        );
        let _ = root.set_attribute("style", &style);
        match theme.as_str() {
            "light" | "dark" => {
                let _ = root.set_attribute("data-theme", &theme);
            }
            _ => {
                let _ = root.remove_attribute("data-theme");
            }
        }
        let _ = root.set_attribute("data-density", &density);
    });

    let folder_width = RwSignal::new(220);
    let list_width = RwSignal::new(340);
    // In a narrow window only the list or the reading pane fits; the stylesheet picks
    // which one from this class.
    let reading_open = Memo::new(move |_| {
        store.draft.with(Option::is_some)
            || (store.message_id.with(Option::is_some) && store.selected.with(Vec::len) <= 1)
    });
    view! {
        <div class="app">
            <main class=move || if reading_open.get() { "panes reading-open" } else { "panes" }>
                <FolderPane width=folder_width.into() />
                <Resizer value=folder_width min=160 max=360 label=t("Resize folder pane") />
                <MessageList width=list_width.into() />
                <Resizer value=list_width min=260 max=560 label=t("Resize message list") />
                <ReadingPane />
            </main>
            <Show when=move || store.welcome.get()>
                <Onboarding />
            </Show>
            <Show when=move || !store.welcome.get() && store.dialog.get().is_none()>
                <WhatsNewDialog />
            </Show>
            <Show when=move || store.dialog.get() == Some(Dialog::AddAccount)>
                <AddAccount />
            </Show>
            <Show when=move || store.dialog.get() == Some(Dialog::Settings)>
                <Settings />
            </Show>
            {move || store.source_of.get().map(|id| view! { <SourceView id=id /> })}
            <ToastBar />
        </div>
    }
}
