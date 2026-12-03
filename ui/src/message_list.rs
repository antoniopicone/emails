//! The middle pane: search, the list chips and the messages, grouped by date.

use std::hash::{Hash, Hasher};

use leptos::ev;
use leptos::html;
use leptos::prelude::*;

use crate::actions::message_menu;
use crate::components::{
    mod_name, modifier, value_of, Avatar, CategoryDot, Chip, Divider, Marked, Place, PopupMenu,
};
use crate::dates::{self, group_label, short_time};
use crate::i18n::{count, t};
use crate::icons::{self, Icon};
use crate::model::{Draft, MessageSummary};
use crate::privacy::{auth_problem, name_problem};
use crate::store::{subject_or_none, use_store, SelectMode};

/// Drag-and-drop type for message ids dragged onto a folder.
pub const DRAG_TYPE: &str = "application/x-emails-messages";

/// A key that changes whenever anything shown in a row does, so only changed rows redraw.
fn row_key(m: &MessageSummary) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        m.id,
        m.unread,
        m.flagged,
        m.pinned,
        &m.categories,
        &m.preview,
        &m.subject,
        &m.auth,
        m.has_attachment,
        m.date,
    )
        .hash(&mut h);
    h.finish()
}

#[component]
fn Row(
    m: MessageSummary,
    query: String,
    menu: RwSignal<Option<(Place, MessageSummary)>>,
) -> impl IntoView {
    let store = use_store();
    let id = m.id;
    let open = move || store.message_id.get() == Some(id);
    let ticked = move || store.selected.with(|s| s.contains(&id));
    let row = NodeRef::<html::Div>::new();
    // Stepping with the arrow keys can open a message out of sight; bring it into view.
    Effect::new(move |_| {
        if open() {
            if let Some(el) = row.get() {
                let options = web_sys::ScrollIntoViewOptions::new();
                options.set_block(web_sys::ScrollLogicalPosition::Nearest);
                el.scroll_into_view_with_scroll_into_view_options(&options);
            }
        }
    });
    // What can be told without opening it: failed sender checks, or a name the address does not match.
    let summary = m.clone();
    let suspicious = Memo::new(move |_| {
        if !store.on("phishing_warnings") {
            return None;
        }
        let server = store.auth_server(summary.account_id);
        auth_problem(summary.auth.as_deref(), server.as_deref())
            .or_else(|| name_problem(&summary.from_name, &summary.from_address))
    });
    let date = dates::from_seconds(m.date);
    let time = short_time(&date, &dates::now());
    let menu_message = m.clone();
    let account_id = m.account_id;
    // The prefetch waiting for the pointer to stay on this row.
    let resting: StoredValue<Option<TimeoutHandle>> = StoredValue::new(None);
    let clear_pending = move || {
        if let Some(handle) = resting.try_get_value().flatten() {
            handle.clear();
        }
    };
    on_cleanup(clear_pending);
    let secondary = if query.is_empty() {
        if m.preview.is_empty() {
            "\u{a0}".to_string()
        } else {
            m.preview.clone()
        }
    } else {
        format!("{} · {}", m.folder_name, m.account_address)
    };
    view! {
        <div
            node_ref=row
            role="option"
            aria-selected=move || ticked().to_string()
            tabindex="0"
            draggable="true"
            class=move || if open() || ticked() { "message-row selected" } else { "message-row" }
            on:dragstart=move |e: ev::DragEvent| {
                let ids = if ticked() { store.selected.get_untracked() } else { vec![id] };
                if let Some(data) = e.data_transfer() {
                    let _ = data.set_data(DRAG_TYPE, &serde_json::json!({ "ids": ids, "accountId": account_id }).to_string());
                    data.set_effect_allowed("move");
                }
            }
            on:click=move |e: ev::MouseEvent| {
                let mode = if e.ctrl_key() || e.meta_key() { SelectMode::Toggle } else if e.shift_key() { SelectMode::Range } else { SelectMode::Single };
                store.select_message(id, mode);
            }
            on:contextmenu=move |e: ev::MouseEvent| {
                e.prevent_default();
                menu.set(Some((Place { x: e.client_x() as f64, y: e.client_y() as f64, from_right: false }, menu_message.clone())));
            }
            on:keydown=move |e: ev::KeyboardEvent| {
                if e.key() == "Enter" {
                    store.select_message(id, SelectMode::Single);
                }
            }
            // Resting on a message gets it ready, so the click shows it at once. Rows that only
            // pass under the pointer while the list scrolls are left alone.
            on:mouseenter=move |_| {
                clear_pending();
                resting.set_value(set_timeout_with_handle(move || store.prefetch(id), std::time::Duration::from_millis(120)).ok());
            }
            on:mouseleave=move |_| clear_pending()
        >
            <Avatar name=m.from_name.clone() address=m.from_address.clone() auth=m.auth.clone().unwrap_or_default() account_id=m.account_id />
            <div class="row-text">
                <div class="row-line">
                    <span class=if m.unread { "sender truncate bold" } else { "sender truncate" }>
                        <Marked text=m.from_name.clone() query=query.clone() />
                    </span>
                    {move || {
                        suspicious.get().map(|reason| {
                            view! {
                                <span class="suspicious" title=crate::i18n::tf("Be careful: {{reason}}", &[("reason", &reason)]) role="img" aria-label=t("Suspicious message")>
                                    <Icon icon=icons::ALERT_TRIANGLE size=15 />
                                </span>
                            }
                        })
                    }}
                    {m.unread.then(|| view! { <span class="unread-dot" aria-label=t("Unread message")></span> })}
                    <span class="row-marks">
                        {m.categories.iter().map(|c| view! { <CategoryDot name=c.clone() /> }).collect_view()}
                        {m.has_attachment.then(|| view! { <Icon icon=icons::PAPERCLIP size=14 /> })}
                        {m.flagged.then(|| view! { <Icon icon=icons::FLAG size=14 class="danger" /> })}
                        {m.pinned.then(|| view! { <Icon icon=icons::PIN size=14 class="brand" /> })}
                    </span>
                    <span class=if m.unread { "row-time brand" } else { "row-time" }>{time}</span>
                </div>
                <div class=if m.unread { "truncate bold" } else { "truncate muted" }>
                    <Marked text=subject_or_none(&m.subject) query=query.clone() />
                </div>
                <div class=if m.unread { "truncate muted" } else { "truncate faint" }>{secondary}</div>
            </div>
        </div>
    }
}

/// A draft kept on this computer. Clicking it opens the composer again.
#[component]
fn DraftRow(d: Draft) -> impl IntoView {
    let store = use_store();
    let id = d.id.unwrap_or_default();
    let open = move || {
        store
            .draft
            .with(|x| x.as_ref().and_then(|x| x.id) == Some(id))
    };
    let text = crate::dom::text_of(&d.html)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    view! {
        <div role="option" aria-selected=move || open().to_string() tabindex="0" class=move || if open() { "message-row draft-row selected" } else { "message-row draft-row" }
            on:click=move |_| store.open_draft(id)
            on:keydown=move |e: ev::KeyboardEvent| if e.key() == "Enter" { store.open_draft(id) }
        >
            <Avatar name=if d.to.is_empty() { "Draft".to_string() } else { d.to.clone() } />
            <div class="row-text">
                <div class="row-line">
                    <span class="truncate">{if d.to.is_empty() { t("(no recipient)") } else { d.to.clone() }}</span>
                    <span class="row-time hide-on-hover">{short_time(&dates::from_seconds(d.updated_at), &dates::now())}</span>
                </div>
                <div class="truncate">{subject_or_none(&d.subject)}</div>
                <div class="truncate muted">{if text.is_empty() { "\u{a0}".to_string() } else { text }}</div>
            </div>
            // The open draft is discarded from the composer, which knows about unsaved typing.
            <Show when=move || !open()>
                <div class="row-tools" on:click=|e| e.stop_propagation()>
                    <button type="button" class="icon-btn small" aria-label=t("Discard draft") title=t("Discard draft") on:click=move |_| store.delete_draft(id)>
                        <Icon icon=icons::TRASH size=16 />
                    </button>
                </div>
            </Show>
        </div>
    }
}

/// Filter row shown under the search box while a search is active.
#[component]
fn SearchChips() -> impl IntoView {
    let store = use_store();
    let dates_list: [(&'static str, &'static str); 4] = [
        ("any", "Any time"),
        ("past-year", "Past year"),
        ("older-1y", "Older than 1 year"),
        ("older-2y", "Older than 2 years"),
    ];
    let filters = store.filters;
    view! {
        <div class="chips" role="toolbar" aria-label=t("Search filters")>
            <Chip on=Signal::derive(move || filters.with(|f| f.account_id.is_none())) on_click=move || store.set_filters(|f| f.account_id = None)>{t("All accounts")}</Chip>
            <For each=move || store.accounts.get() key=|a| a.id let:a>
                {
                    let id = a.id;
                    view! { <Chip on=Signal::derive(move || filters.with(|f| f.account_id == Some(id))) on_click=move || store.set_filters(move |f| f.account_id = Some(id))>{a.address}</Chip> }
                }
            </For>
            <Divider />
            <Chip on=Signal::derive(move || filters.with(|f| f.has_attachment)) on_click=move || store.set_filters(|f| f.has_attachment = !f.has_attachment)>
                <Icon icon=icons::PAPERCLIP size=15 />
                {t("Has attachment")}
            </Chip>
            <Divider />
            {dates_list
                .into_iter()
                .map(|(value, label)| view! { <Chip on=Signal::derive(move || filters.with(|f| f.date == value)) on_click=move || store.set_filters(move |f| f.date = value.into())>{t(label)}</Chip> })
                .collect_view()}
            <Chip on=Signal::derive(move || filters.with(|f| f.date == "custom")) on_click=move || store.set_filters(|f| f.date = "custom".into())>
                <Icon icon=icons::CALENDAR size=15 />
                {t("Custom range")}
            </Chip>
            <Show when=move || filters.with(|f| f.date == "custom")>
                <span class="date-range">
                    <input type="date" class="date-box" aria-label=t("From date") on:change=move |e| { let v = value_of(&e); store.set_filters(move |f| f.after = dates::day_to_seconds(&v, 0)) } />
                    {t("to")}
                    <input type="date" class="date-box" aria-label=t("To date") on:change=move |e| { let v = value_of(&e); store.set_filters(move |f| f.before = dates::day_to_seconds(&v, 1)) } />
                </span>
            </Show>
        </div>
    }
}

/// Messages already sorted newest first, in sections that share a label.
fn sections(
    items: Vec<MessageSummary>,
    label: impl Fn(&MessageSummary) -> String,
) -> Vec<(String, Vec<MessageSummary>)> {
    let mut out: Vec<(String, Vec<MessageSummary>)> = Vec::new();
    for m in items {
        let l = label(&m);
        match out.last_mut() {
            Some((last, list)) if *last == l => list.push(m),
            _ => out.push((l, vec![m])),
        }
    }
    out
}

#[component]
pub fn MessageList(width: Signal<i32>) -> impl IntoView {
    let store = use_store();
    let search = NodeRef::<html::Input>::new();
    let scroller = NodeRef::<html::Div>::new();
    scroller.on_load(|el| crate::kinetic::attach(el.into()));
    // Ctrl+K (or Ctrl+E, as in Outlook) jumps to search.
    let handle = window_event_listener(ev::keydown, move |e| {
        if modifier(&e) && matches!(e.key().to_lowercase().as_str(), "k" | "e") {
            e.prevent_default();
            if let Some(input) = search.get() {
                let _ = input.focus();
            }
        }
    });
    on_cleanup(move || handle.remove());
    let menu: RwSignal<Option<(Place, MessageSummary)>> = RwSignal::new(None);
    let query = Memo::new(move |_| store.query.with(|q| q.trim().to_string()));
    let folder = Memo::new(move |_| store.current_folder());
    let is_inbox = move || {
        folder.with(|f| f.as_ref().is_some_and(|f| f.role == "inbox")) && store.on("focused_inbox")
    };

    let groups = Memo::new(move |_| {
        let items = store.items.get();
        let _ = crate::i18n::language();
        if !query.with(String::is_empty) {
            return sections(items, |m| {
                dates::from_seconds(m.date).get_full_year().to_string()
            });
        }
        let now = dates::now();
        let only = store.only.get();
        let rest = sections(items.into_iter().filter(|m| !m.pinned).collect(), |m| {
            group_label(&dates::from_seconds(m.date), &now)
        });
        let pins: Vec<MessageSummary> = store.pinned.with(|p| {
            p.iter()
                .filter(|m| {
                    only == "all"
                        || if only == "unread" {
                            m.unread
                        } else {
                            m.flagged
                        }
                })
                .cloned()
                .collect()
        });
        if pins.is_empty() {
            rest
        } else {
            std::iter::once((t("Pinned"), pins)).chain(rest).collect()
        }
    });
    // Drafts written here are listed above the server's Drafts folder of the same account.
    let drafts = Memo::new(move |_| match folder.get() {
        Some(f) if f.role == "drafts" && query.with(String::is_empty) => store.drafts.with(|d| {
            d.iter()
                .filter(|x| x.account_id == f.account_id)
                .cloned()
                .collect()
        }),
        _ => Vec::new(),
    });
    let empty = move || {
        store.items.with(Vec::is_empty)
            && store.pinned.with(Vec::is_empty)
            && drafts.with(Vec::is_empty)
    };
    let chips = move || {
        let mut list = vec![
            ("all", t("All")),
            ("unread", t("Unread")),
            ("flagged", t("Flagged")),
        ];
        if is_inbox() {
            list.push(("other", t("Other")));
        }
        list
    };
    let empty_text = move || {
        if !query.with(String::is_empty) {
            t("No mail matches. Try fewer words or another date range.")
        } else if folder.with(Option::is_none) {
            t("Add an account to see your mail.")
        } else {
            match store.only.get() {
                "other" => t("No mailings here."),
                "unread" => t("No unread mail here."),
                "flagged" => t("No flagged mail here."),
                _ => t("This folder is empty."),
            }
        }
    };

    view! {
        <section class="message-list" style=move || format!("width:{}px", width.get()) aria-label=t("Messages")>
            <div class="list-head">
                <label class=move || if store.query.with(String::is_empty) { "search" } else { "search active" }>
                    <Icon icon=icons::SEARCH size=16 class="faint" />
                    <input
                        node_ref=search
                        prop:value=move || store.query.get()
                        on:input=move |e| store.set_query(value_of(&e))
                        on:keydown=move |e: ev::KeyboardEvent| if e.key() == "Escape" { store.set_query(String::new()) }
                        placeholder=move || t("Search mail")
                        title=move || t("Try from:name, has:attachment or before:2024-01-31")
                        aria-label=move || t("Search mail")
                    />
                    {move || {
                        if store.query.with(String::is_empty) {
                            view! { <span class="kbd">{format!("{} K", mod_name())}</span> }.into_any()
                        } else {
                            view! {
                                <button type="button" class="clear" aria-label=t("Clear search") on:click=move |_| store.set_query(String::new())>
                                    <Icon icon=icons::X size=16 />
                                </button>
                            }
                            .into_any()
                        }
                    }}
                </label>
                {move || {
                    if query.with(String::is_empty) {
                        view! {
                            <div class="chips" role="toolbar" aria-label=t("Show")>
                                {chips()
                                    .into_iter()
                                    .map(|(value, name)| {
                                        view! {
                                            <button type="button" aria-pressed=move || (store.only.get() == value).to_string() class=move || if store.only.get() == value { "list-chip on" } else { "list-chip" } on:click=move |_| store.set_only(value)>
                                                {name}
                                            </button>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        }
                        .into_any()
                    } else {
                        view! {
                            <SearchChips />
                            <div class="result-line">
                                <span>{move || count(store.items.with(Vec::len), "1 result", "{{count}} results")}</span>
                                <span class="push">{t("Newest first")}</span>
                            </div>
                        }
                        .into_any()
                    }
                }}
            </div>
            <div
                node_ref=scroller
                class="list-scroll"
                role="listbox"
                aria-multiselectable="true"
                aria-label=t("Message list")
                on:scroll=move |e: ev::Event| {
                    let el: web_sys::Element = wasm_bindgen::JsCast::unchecked_into(e.target().unwrap());
                    if el.scroll_height() - el.scroll_top() - el.client_height() < 600 {
                        store.load_more();
                    }
                }
            >
                <div class="scroll-body">
                <Show when=move || !drafts.with(Vec::is_empty)>
                    <div class="group-label">{t("Written here")}</div>
                    <For each=move || drafts.get() key=|d| (d.id, d.updated_at, d.subject.clone(), d.to.clone()) let:d>
                        <DraftRow d=d />
                    </For>
                </Show>
                // Groups are keyed by their label; each reads its own rows, so a changed
                // message redraws only its row.
                <For each=move || groups.with(|g| g.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>()) key=move |label| (label.clone(), query.get_untracked()) let:label>
                    {
                        let q = query.get_untracked();
                        let mine = label.clone();
                        let rows = move || groups.with(|g| g.iter().find(|(l, _)| *l == mine).map(|(_, items)| items.clone()).unwrap_or_default());
                        view! {
                            <div>
                                <div class="group-label">{label}</div>
                                <For each=rows key=|m| row_key(m) let:m>
                                    <Row m=m query=q.clone() menu=menu />
                                </For>
                            </div>
                        }
                    }
                </For>
                <Show when=empty>
                    <p class="empty">{empty_text}</p>
                </Show>
                <Show when=move || !query.with(String::is_empty)>
                    <button type="button" class="link-btn center" on:click=move |_| store.search_server()>{t("Search the server for more")}</button>
                </Show>
                </div>
            </div>
            {move || {
                menu.get().map(|(place, m)| {
                    let items = message_menu(store, &m);
                    view! { <PopupMenu place=place items=items on_close=move || menu.set(None) /> }
                })
            }}
        </section>
    }
}
