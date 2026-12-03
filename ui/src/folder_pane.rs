//! The sidebar: favourites, every account's folders, and what sync is doing.

use leptos::ev;
use leptos::prelude::*;

use crate::actions::folder_label;
use crate::components::{Button, MenuItem, Place, PopupMenu};
use crate::i18n::{t, tf};
use crate::icons::{self, Icon, IconData};
use crate::message_list::DRAG_TYPE;
use crate::model::{Folder, MoveTarget, Progress};
use crate::store::{all_inboxes, use_store, Dialog, ALL_INBOXES};

fn role_icon(role: &str) -> IconData {
    match role {
        "inbox" => icons::INBOX,
        "drafts" => icons::PENCIL,
        "sent" => icons::SEND,
        "trash" => icons::TRASH,
        "junk" => icons::MAIL_OFF,
        "archive" => icons::ARCHIVE,
        _ => icons::FOLDER,
    }
}

/// What a drag from the message list carries.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Dragged {
    ids: Vec<i64>,
    account_id: i64,
}

/// One folder. `label` replaces its name where that alone would be unclear (favourites).
#[component]
fn FolderRow(
    folder: Folder,
    #[prop(optional)] label: Option<String>,
    #[prop(optional)] pinned: bool,
) -> impl IntoView {
    let store = use_store();
    let label = label.filter(|l| !l.is_empty());
    let id = folder.id;
    let selected =
        move || store.folder_id.get() == Some(id) && store.query.with(|q| q.trim().is_empty());
    let over = RwSignal::new(false);
    let menu: RwSignal<Option<Place>> = RwSignal::new(None);
    // "All inboxes" is not a real folder: nothing can be moved into it or starred.
    let real = id != ALL_INBOXES;
    let icon = if pinned && real {
        icons::STAR
    } else {
        role_icon(&folder.role)
    };
    let f = folder.clone();
    let name = move || {
        label.clone().unwrap_or_else(|| {
            if f.id == ALL_INBOXES {
                t("All inboxes")
            } else {
                folder_label(&f.role, &f.name)
            }
        })
    };
    let name_for_menu = name.clone();
    let folder_for_drop = folder.clone();
    let folder_for_menu = folder.clone();
    let unread = folder.unread;
    view! {
        <button
            type="button"
            class=move || format!("folder-row {}", if over.get() { "over" } else if selected() { "selected" } else { "" })
            aria-current=move || selected().to_string()
            title=name.clone()
            on:click=move |_| store.select_folder(id)
            on:contextmenu=move |e: ev::MouseEvent| {
                e.prevent_default();
                menu.set(Some(Place { x: e.client_x() as f64, y: e.client_y() as f64, from_right: false }));
            }
            on:dragover=move |e: ev::DragEvent| {
                let carries = e.data_transfer().is_some_and(|d| d.types().includes(&DRAG_TYPE.into(), 0));
                if real && carries {
                    e.prevent_default();
                    over.set(true);
                }
            }
            on:dragleave=move |_| over.set(false)
            on:drop=move |e: ev::DragEvent| {
                e.prevent_default();
                over.set(false);
                let Some(data) = e.data_transfer().and_then(|d| d.get_data(DRAG_TYPE).ok()) else { return };
                let Ok(dragged) = serde_json::from_str::<Dragged>(&data) else { return };
                if dragged.account_id != folder_for_drop.account_id {
                    store.show_toast(t("Messages can only be moved within their own account."), None, None);
                } else {
                    store.move_messages(dragged.ids, MoveTarget::Folder(folder_for_drop.id));
                }
            }
        >
            <Icon icon=icon />
            <span class="truncate">{name.clone()}</span>
            {(unread > 0).then(|| view! { <span class="count">{unread}</span> })}
        </button>
        {move || {
            menu.get().map(|place| {
                let folder = folder_for_menu.clone();
                let shown = name_for_menu();
                let mut items = vec![{
                    let folder = folder.clone();
                    MenuItem::action(t("Mark all as read"), Some(icons::MAIL_OPENED), move || store.mark_folder_read(folder.clone(), shown.clone()))
                }];
                if real {
                    let label = if folder.favorite { t("Remove from Favorites") } else { t("Add to Favorites") };
                    items.push(MenuItem::action(label, Some(icons::STAR), move || store.toggle_favorite(folder.clone())));
                }
                view! { <PopupMenu place=place items=items on_close=move || menu.set(None) /> }
            })
        }}
    }
}

/// The name an account goes by in the sidebar: its label, else its address.
pub fn account_name(a: &crate::model::Account) -> String {
    if a.label.trim().is_empty() { a.address.clone() } else { a.label.clone() }
}

/// An account: its name as a header that folds its folders away, its standard folders,
/// the rest behind "More".
#[component]
fn AccountFolders(name: String, address: String, account_id: i64) -> impl IntoView {
    let store = use_store();
    let folders = Memo::new(move |_| {
        store.folders.with(|f| {
            f.iter()
                .filter(|x| x.account_id == account_id)
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let open = RwSignal::new(false);
    // Open when the folder shown is one of the extra ones, so the selection is never hidden.
    let shown = move || {
        open.get()
            || folders.with(|f| {
                f.iter()
                    .any(|x| x.role == "custom" && Some(x.id) == store.folder_id.get())
            })
    };
    // Folded accounts are remembered, by id, between runs.
    let folded = move || {
        store
            .setting("collapsed_accounts")
            .is_some_and(|s| serde_json::from_str::<Vec<i64>>(&s).is_ok_and(|ids| ids.contains(&account_id)))
    };
    let toggle = move |_| {
        let mut ids: Vec<i64> = store
            .untracked_setting("collapsed_accounts")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if let Some(at) = ids.iter().position(|x| *x == account_id) {
            ids.remove(at);
        } else {
            ids.push(account_id);
        }
        store.set_setting("collapsed_accounts", &serde_json::to_string(&ids).unwrap_or_default());
    };
    // A folded account still says how much waits in it.
    let unread = move || folders.with(|f| f.iter().filter(|x| x.role == "inbox").map(|x| x.unread).sum::<i64>());
    view! {
        <section class="account-folders">
            <button type="button" class="account-label" aria-expanded=move || (!folded()).to_string() title=address on:click=toggle>
                {move || view! { <Icon icon=if folded() { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN } size=14 /> }}
                <span class="truncate">{name}</span>
                {move || (folded() && unread() > 0).then(|| view! { <span class="count">{unread()}</span> })}
            </button>
            <Show when=move || !folded()>
                <For each=move || folders.get().into_iter().filter(|f| f.role != "custom") key=|f| (f.id, f.unread, f.favorite, f.name.clone()) let:f>
                    <FolderRow folder=f />
                </For>
                <Show when=move || folders.with(|f| f.iter().any(|x| x.role == "custom"))>
                    <button type="button" class="folder-row" aria-expanded=move || shown().to_string() on:click=move |_| open.set(!shown())>
                        <Icon icon=icons::DOTS />
                        {move || if shown() { t("Less") } else { t("More") }}
                    </button>
                </Show>
                <Show when=shown>
                    <For each=move || folders.get().into_iter().filter(|f| f.role == "custom") key=|f| (f.id, f.unread, f.favorite, f.name.clone()) let:f>
                        <FolderRow folder=f />
                    </For>
                </Show>
            </Show>
        </section>
    }
}

/// "All inboxes", which opens to show each account's inbox and its unread count.
#[component]
fn AllInboxes() -> impl IntoView {
    let store = use_store();
    let expanded = move || store.setting("inboxes_expanded").as_deref() == Some("yes");
    let all = move || {
        let all = store.folders.with(|f| all_inboxes(f));
        view! { <FolderRow folder=all /> }
    };
    // One row per account that has an inbox, in the order of the accounts.
    let inboxes = move || {
        let accounts = store.accounts.get();
        store.folders.with(|folders| {
            accounts
                .iter()
                .filter_map(|a| {
                    folders
                        .iter()
                        .find(|f| f.account_id == a.id && f.role == "inbox")
                        .map(|f| (f.clone(), account_name(a)))
                })
                .collect::<Vec<_>>()
        })
    };
    view! {
        <div class="all-inboxes">
            {all}
            <button
                type="button"
                class="expander"
                aria-label=move || t("Show each inbox")
                title=move || t("Show each inbox")
                aria-expanded=move || expanded().to_string()
                on:click=move |_| store.set_setting("inboxes_expanded", if expanded() { "no" } else { "yes" })
            >
                {move || view! { <Icon icon=if expanded() { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT } size=16 /> }}
            </button>
        </div>
        <Show when=expanded>
            <div class="sub-inboxes">
                <For each=inboxes key=|item| (item.0.id, item.0.unread, item.1.clone()) let:item>
                    <FolderRow folder=item.0 label=item.1 />
                </For>
            </div>
        </Show>
    }
}

/// One line describing what sync is doing for an account.
pub fn status_text(p: Option<&Progress>) -> String {
    let Some(p) = p else { return String::new() };
    let number = |n: u64| {
        let digits = n.to_string();
        let sep = if crate::i18n::is_italian() { "." } else { "," };
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push_str(sep);
            }
            out.push(c);
        }
        out
    };
    match p.phase.as_str() {
        "folders" => t("Checking folders…"),
        "headers" => tf(
            "Syncing {{message}}: {{done}} of {{total}}",
            &[
                ("message", &p.message),
                ("done", &number(p.done)),
                ("total", &number(p.total)),
            ],
        ),
        "bodies" => tf(
            "Downloading mail text: {{done}} of {{total}}",
            &[("done", &number(p.done)), ("total", &number(p.total))],
        ),
        "idle" => t("Up to date"),
        _ => p.message.clone(),
    }
}

/// The line at the bottom of the sidebar: what sync is doing. A click shows every account.
#[component]
fn SyncStatus() -> impl IntoView {
    let store = use_store();
    let open: RwSignal<Option<(f64, f64)>> = RwSignal::new(None);
    let handle = window_event_listener(ev::keydown, move |e| {
        if e.key() == "Escape" {
            open.set(None);
        }
    });
    on_cleanup(move || handle.remove());
    let state = Memo::new(move |_| {
        let progress = store.progress.get();
        let all: Vec<Progress> = store.accounts.with(|a| {
            a.iter()
                .filter_map(|x| progress.get(&x.id).cloned())
                .collect()
        });
        let failed = all.iter().find(|p| p.phase == "error").cloned();
        let busy = all
            .iter()
            .find(|p| p.phase != "idle" && p.phase != "error")
            .cloned();
        (failed, busy)
    });
    let text = move || {
        let (failed, busy) = state.get();
        failed
            .as_ref()
            .or(busy.as_ref())
            .map(|p| status_text(Some(p)))
            .unwrap_or_else(|| t("Up to date"))
    };
    view! {
        <button
            type="button"
            class=move || if state.get().0.is_some() { "sync-status failed" } else { "sync-status" }
            aria-haspopup="dialog"
            aria-expanded=move || open.get().is_some().to_string()
            title=move || format!("{}. {}", text(), t("Click to see each account."))
            on:click=move |e: ev::MouseEvent| {
                let Some(target) = e.current_target() else { return };
                let el: web_sys::Element = wasm_bindgen::JsCast::unchecked_into(target);
                let r = el.get_bounding_client_rect();
                let height = web_sys::window().and_then(|w| w.inner_height().ok()).and_then(|v| v.as_f64()).unwrap_or(800.0);
                open.set(Some((r.left(), height - r.top() + 4.0)));
            }
        >
            {move || {
                let (failed, busy) = state.get();
                let (icon, spin) = if failed.is_some() { (icons::ALERT_CIRCLE, false) } else if busy.is_some() { (icons::REFRESH, true) } else { (icons::CIRCLE_CHECK, false) };
                view! { <Icon icon=icon size=16 class=if spin { "spin" } else { "" } /> }
            }}
            <span class="truncate" role="status">{text}</span>
        </button>
        {move || {
            open.get().map(|(left, bottom)| {
                view! {
                    <div class="popup-layer" on:mousedown=move |_| open.set(None)>
                        <div role="dialog" aria-label=t("Sync status") class="popup sync-popup" style=format!("left:{left}px;bottom:{bottom}px") on:mousedown=|e| e.stop_propagation()>
                            <div class="popup-title">{t("Sync status")}</div>
                            <Show when=move || store.accounts.with(Vec::is_empty)>
                                <p class="muted small">{t("No accounts yet.")}</p>
                            </Show>
                            <For each=move || store.accounts.get() key=|a| a.id let:a>
                                {
                                    let id = a.id;
                                    let p = move || store.progress.with(|p| p.get(&id).cloned());
                                    view! {
                                        <div class="sync-account">
                                            {move || {
                                                let p = p();
                                                let bad = p.as_ref().is_some_and(|p| p.phase == "error");
                                                let icon = if bad { icons::ALERT_CIRCLE } else if p.as_ref().is_none_or(|p| p.phase == "idle") { icons::CIRCLE_CHECK } else { icons::REFRESH };
                                                view! { <Icon icon=icon size=16 class=if bad { "danger" } else { "faint" } /> }
                                            }}
                                            <div class="grow">
                                                <div class="selectable truncate">{a.address.clone()}</div>
                                                <div class=move || if p().is_some_and(|p| p.phase == "error") { "selectable small danger wrap" } else { "selectable small muted wrap" }>
                                                    {move || {
                                                        let text = status_text(p().as_ref());
                                                        if text.is_empty() { t("Waiting…") } else { text }
                                                    }}
                                                </div>
                                            </div>
                                        </div>
                                    }
                                }
                            </For>
                            <div class="row gap">
                                <Button class="small-btn" on_click=Callback::new(move |_| store.sync_now())>{t("Sync now")}</Button>
                                <Show when=move || state.get().0.is_some()>
                                    <Button class="small-btn" on_click=Callback::new(move |_| {
                                        open.set(None);
                                        store.open_dialog(Some(Dialog::Settings), Some("accounts"));
                                    })>
                                        {t("Account settings")}
                                    </Button>
                                </Show>
                            </div>
                        </div>
                    </div>
                }
            })
        }}
    }
}

#[component]
pub fn FolderPane(width: Signal<i32>) -> impl IntoView {
    let store = use_store();
    let scroller = NodeRef::<leptos::html::Div>::new();
    scroller.on_load(|el| crate::kinetic::attach(el.into()));
    // With several accounts, a folder name alone does not say whose it is.
    let favorites = Memo::new(move |_| {
        let accounts = store.accounts.get();
        store.folders.with(|folders| {
            folders
                .iter()
                .filter(|f| f.favorite && f.role != "inbox")
                .map(|f| {
                    let owner = (accounts.len() > 1).then(|| {
                        format!(
                            "{} · {}",
                            f.name,
                            accounts
                                .iter()
                                .find(|a| a.id == f.account_id)
                                .map(account_name)
                                .unwrap_or_default()
                        )
                    });
                    (f.clone(), owner)
                })
                .collect::<Vec<_>>()
        })
    });
    view! {
        <nav class="folder-pane" style=move || format!("width:{}px", width.get()) aria-label=t("Folders")>
            <div class="pane-head">
                <span class="app-name truncate">"emails"</span>
                <button type="button" class="head-btn push" aria-label=t("New mail") title=t("New mail") on:click=move |_| store.compose(Default::default())>
                    <Icon icon=icons::PENCIL />
                </button>
                <button type="button" class="head-btn" aria-label=t("Settings") title=t("Settings") on:click=move |_| store.open_dialog(Some(Dialog::Settings), None)>
                    <Icon icon=icons::SETTINGS />
                </button>
            </div>
            // Only the folders scroll: the header above and the sync line below stay in place.
            <div class="folder-scroll" node_ref=scroller>
                <div class="scroll-body">
                <Show when=move || !store.accounts.with(Vec::is_empty)>
                    <AllInboxes />
                </Show>
                <For each=move || favorites.get() key=|item| (item.0.id, item.0.unread, item.1.clone()) let:item>
                    <FolderRow folder=item.0 label=item.1.unwrap_or_default() pinned=true />
                </For>
                <For each=move || store.accounts.get() key=|a| (a.id, a.address.clone(), a.label.clone()) let:a>
                    <AccountFolders name=account_name(&a) address=a.address account_id=a.id />
                </For>
                <Show when=move || store.ready.get() && store.accounts.with(Vec::is_empty)>
                    <button type="button" class="folder-row brand" on:click=move |_| store.open_dialog(Some(Dialog::AddAccount), None)>
                        <Icon icon=icons::PLUS />
                        {t("Add account")}
                    </button>
                </Show>
                </div>
            </div>
            <SyncStatus />
        </nav>
    }
}
