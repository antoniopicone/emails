//! The right pane: the open message, the composer, or a short hint.

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::actions::{message_menu, move_items, snooze_items};
use crate::api;
use crate::components::{
    file_size, modifier, value_of, Avatar, Button, CategoryDot, IconButton, Marked, Menu, MenuItem,
    Place, PopupMenu,
};
use crate::composer::Composer;
use crate::dates::{self, long_time, short_time};
use crate::dom::paragraphs;
use crate::html_body::HtmlBody;
use crate::i18n::{t, tf};
use crate::icons::{self, Icon};
use crate::model::{Draft, MessageDetail, MoveTarget};
use crate::privacy::{auth_problem, clean_mail, name_problem, sender_confirmed, Cleaned};
use crate::store::{subject_or_none, use_store, Dialog, ReplyKind, SelectMode};

/// "3 trackers removed", in words that say what was done.
fn tracker_note(pixels: usize, links: usize) -> Option<String> {
    let mut parts = Vec::new();
    if pixels > 0 {
        parts.push(if pixels == 1 {
            t("One tracking image removed")
        } else {
            tf(
                "{{count}} tracking images removed",
                &[("count", &pixels.to_string())],
            )
        });
    }
    if links > 0 {
        parts.push(if links == 1 {
            t("Tracking removed from one link")
        } else {
            tf(
                "Tracking removed from {{count}} links",
                &[("count", &links.to_string())],
            )
        });
    }
    (!parts.is_empty()).then(|| format!("{}: {}.", t("Privacy"), parts.join(", ")))
}

#[component]
fn Centered(children: Children) -> impl IntoView {
    view! { <section class="reading centered" aria-label=t("Reading pane")>{children()}</section> }
}

/// The reply box under a message. A short answer is typed and sent right here;
/// attaching, the signature or forwarding opens the full composer with the text carried over.
#[component]
fn QuickReply(to: String) -> impl IntoView {
    let store = use_store();
    let text = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let area = NodeRef::<html::Textarea>::new();
    let as_html = move || paragraphs(text.get_untracked().trim());
    let send = move || {
        if busy.get_untracked() {
            return;
        }
        if text.with_untracked(|t| t.trim().is_empty()) {
            if let Some(a) = area.get() {
                let _ = a.focus();
            }
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match store.quick_reply(text.get_untracked()).await {
                Ok(()) => text.set(String::new()),
                Err(e) => store.show_toast(e, None, None),
            }
            busy.set(false);
        });
    };
    let placeholder = tf("Reply to {{to}}", &[("to", &to)]);
    view! {
        <div class="quick-reply">
            <div class="quick-box">
                <textarea
                    id="quick-reply"
                    node_ref=area
                    class="selectable"
                    prop:value=move || text.get()
                    rows=move || text.with(|t| t.split('\n').count()).clamp(2, 8)
                    on:input=move |e| text.set(value_of(&e))
                    on:keydown=move |e: ev::KeyboardEvent| {
                        // Keep typing keys (Delete, arrows) away from the message shortcuts.
                        e.stop_propagation();
                        if modifier(&e) && e.key() == "Enter" {
                            send();
                        }
                    }
                    placeholder=placeholder.clone()
                    aria-label=placeholder
                ></textarea>
                <div class="quick-tools">
                    <button type="button" class="tool" aria-label=t("Attach a file") title=t("Attach a file") on:click=move |_| store.reply(ReplyKind::Reply, as_html())>
                        <Icon icon=icons::PAPERCLIP />
                    </button>
                    <button type="button" class="tool" aria-label=t("Signature and formatting") title=t("Signature and formatting") on:click=move |_| store.reply(ReplyKind::Reply, as_html())>
                        <Icon icon=icons::SIGNATURE />
                    </button>
                    <button type="button" class="text-btn push" on:click=move |_| store.reply(ReplyKind::Forward, as_html())>{t("Forward")}</button>
                    <button type="button" class="send-btn" on:click=move |_| send()>{move || if busy.get() { t("Sending…") } else { t("Send") }}</button>
                </div>
            </div>
        </div>
    }
}

/// Plain-text mail, with web addresses turned into links that open in the browser.
#[component]
fn PlainText(text: String, query: String) -> impl IntoView {
    let store = use_store();
    let mut parts: Vec<(String, bool)> = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = rest
        .find("http://")
        .into_iter()
        .chain(rest.find("https://"))
        .min()
    {
        let end = rest[at..]
            .find(|c: char| c.is_whitespace() || "<>\"')]".contains(c))
            .map_or(rest.len(), |e| at + e);
        parts.push((rest[..at].to_string(), false));
        parts.push((rest[at..end].to_string(), true));
        rest = &rest[end..];
    }
    parts.push((rest.to_string(), false));
    parts
        .into_iter()
        .map(|(part, link)| {
            if link {
                let (target, href, title) = (part.clone(), part.clone(), part.clone());
                view! {
                    <a href=href title=title class="text-link" on:click=move |e: ev::MouseEvent| {
                        e.prevent_default();
                        let target = target.clone();
                        spawn_local(async move { store.toast_error(api::open_link(&target).await) });
                    }>{part}</a>
                }
                .into_any()
            } else {
                view! { <Marked text=part query=query.clone() /> }.into_any()
            }
        })
        .collect_view()
}

/// One quiet line that says the message is suspicious; "Details" lists why.
#[component]
fn Warning(id: i64, reasons: Vec<(String, String)>) -> impl IntoView {
    let store = use_store();
    let open = RwSignal::new(false);
    let first = t(&reasons[0].0);
    let more = reasons.len() - 1;
    view! {
        <div class="warning" role="alert">
            <div class="row gap">
                <Icon icon=icons::ALERT_TRIANGLE size=17 />
                <span class="grow truncate">
                    {move || {
                        if open.get() {
                            t("Be careful with this message")
                        } else if more > 0 {
                            tf("{{reason}}, and {{count}} more reasons", &[("reason", &first), ("count", &more.to_string())])
                        } else {
                            first.clone()
                        }
                    }}
                </span>
                <button type="button" class="warning-btn" aria-expanded=move || open.get().to_string() on:click=move |_| open.update(|o| *o = !*o)>
                    {move || if open.get() { t("Hide") } else { t("Details") }}
                </button>
                <button type="button" class="warning-btn" on:click=move |_| store.block_sender(id, false)>{t("Block")}</button>
            </div>
            <Show when=move || open.get()>
                <ul class="selectable warning-list">{reasons.iter().map(|(_, text)| view! { <li>{text.clone()}</li> }).collect_view()}</ul>
            </Show>
        </div>
    }
}

/// Offers to unsubscribe from a mailing; asks once before doing it.
#[component]
fn Unsubscribe(sender: String, kind: String, to: String) -> impl IntoView {
    let store = use_store();
    let asking = RwSignal::new(false);
    let busy = RwSignal::new(false);
    // Say where the request goes: the address comes from the message.
    let how = match kind.as_str() {
        "one-click" => tf(
            "emails sends the request to {{to}} for you.",
            &[("to", &to)],
        ),
        "mail" => tf(
            "emails sends an unsubscribe message from your address to {{to}}.",
            &[("to", &to)],
        ),
        _ => tf(
            "The unsubscribe page at {{to}} opens in your browser.",
            &[("to", &to)],
        ),
    };
    let question = format!(
        "{} {how}",
        tf(
            "Ask {{sender}} to stop sending you mail?",
            &[("sender", &sender)]
        )
    );
    view! {
        <div class="notice">
            {move || {
                if asking.get() {
                    view! {
                        <span>{question.clone()}</span>
                        <Button primary=true class="small-btn push" on_click=Callback::new(move |_| {
                            busy.set(true);
                            spawn_local(async move {
                                store.unsubscribe().await;
                                busy.set(false);
                                asking.set(false);
                            });
                        })>
                            {move || if busy.get() { t("Sending…") } else { t("Unsubscribe") }}
                        </Button>
                        <Button class="small-btn" on_click=Callback::new(move |_| asking.set(false))>{t("Cancel")}</Button>
                    }
                    .into_any()
                } else {
                    view! {
                        {t("This is a mailing.")}
                        <Button class="small-btn push" on_click=Callback::new(move |_| asking.set(true))>{t("Unsubscribe")}</Button>
                    }
                    .into_any()
                }
            }}
        </div>
    }
}

/// One attachment: clicking the name opens it; the arrow offers to save it.
#[component]
fn AttachmentChip(id: i64, index: usize, name: String, size: i64) -> impl IntoView {
    let store = use_store();
    let open = {
        let name = name.clone();
        move || {
            let name = name.clone();
            store.show_toast(tf("Opening {{name}}…", &[("name", &name)]), None, None);
            spawn_local(
                async move { store.toast_error(api::open_attachment(id, index, &name).await) },
            );
        }
    };
    let save = {
        let name = name.clone();
        move || {
            let name = name.clone();
            spawn_local(async move {
                match api::save_attachment(id, index, &name).await {
                    Ok(true) => {
                        store.show_toast(tf("{{name}} saved", &[("name", &name)]), None, None)
                    }
                    Ok(false) => {}
                    Err(e) => store.show_toast(e, None, None),
                }
            });
        }
    };
    let open_click = open.clone();
    let label = tf("More for {{name}}", &[("name", &name)]);
    view! {
        <div class="attachment">
            <button type="button" class="attachment-open" title=tf("Open {{name}}", &[("name", &name)]) on:click=move |_| open_click()>
                <Icon icon=icons::FILE_TEXT />
                {format!("{name} · {}", file_size(size))}
            </button>
            <Menu
                label=label
                icon=icons::CHEVRON_DOWN
                size=16
                items=Callback::new(move |_| {
                    let (open, save) = (open.clone(), save.clone());
                    vec![MenuItem::action(t("Open"), Some(icons::EXTERNAL_LINK), open), MenuItem::action(t("Save as…"), Some(icons::DEVICE_FLOPPY), save)]
                })
            />
        </div>
    }
}

/// The sender's address in the message header. A click or a right-click offers what can
/// be done with it.
#[component]
fn SenderAddress(address: String, message_id: i64, account_id: i64) -> impl IntoView {
    let store = use_store();
    let menu: RwSignal<Option<Place>> = RwSignal::new(None);
    let open = move |e: ev::MouseEvent| {
        e.prevent_default();
        menu.set(Some(Place { x: e.client_x() as f64, y: e.client_y() as f64, from_right: false }));
    };
    let items = {
        let address = address.clone();
        move || {
            let (copy, write, search) = (address.clone(), address.clone(), address.clone());
            vec![
                MenuItem::action(t("Copy address"), Some(icons::COPY), move || {
                    let text = copy.clone();
                    spawn_local(async move {
                        let copied = match web_sys::window().map(|w| w.navigator().clipboard()) {
                            Some(c) => wasm_bindgen_futures::JsFuture::from(c.write_text(&text)).await.is_ok(),
                            None => false,
                        };
                        store.show_toast(if copied { t("Copied") } else { t("Could not copy. Select the text and copy it.") }, None, None);
                    });
                }),
                MenuItem::action(t("New mail to this address"), Some(icons::PENCIL), move || {
                    store.compose(Draft { account_id, to: write.clone(), ..Default::default() })
                }),
                MenuItem::action(t("Search for this address"), Some(icons::SEARCH), move || {
                    // In a narrow window the message hides the list with the results.
                    let narrow = web_sys::window().and_then(|w| w.inner_width().ok()).and_then(|v| v.as_f64()).is_some_and(|w| w < 900.0);
                    if narrow {
                        store.close_message();
                    }
                    store.set_query(search.clone());
                }),
                MenuItem::Divider,
                MenuItem::danger(t("Block sender"), Some(icons::BAN), move || store.block_sender(message_id, false)),
            ]
        }
    };
    (!address.is_empty()).then(move || {
        view! {
            <button type="button" class="sender-address" aria-haspopup="menu" on:click=open on:contextmenu=open>{address.clone()}</button>
            {move || menu.get().map(|place| view! { <PopupMenu place=place items=items() on_close=move || menu.set(None) /> })}
        }
    })
}

/// The message itself, once loaded.
#[component]
fn Message(m: MessageDetail) -> impl IntoView {
    let store = use_store();
    let id = m.id;
    let scroller = NodeRef::<html::Section>::new();
    scroller.on_load(|el| crate::kinetic::attach(el.into()));
    let query = move || store.query.with(|q| q.trim().to_string());
    let auth_server = store.auth_server(m.account_id);
    let is_draft = store
        .folders
        .with_untracked(|f| f.iter().any(|x| x.id == m.folder_id && x.role == "drafts"));
    let cleaned: Option<Cleaned> = m
        .html
        .as_ref()
        .map(|html| clean_mail(html, store.on("block_trackers")));
    let now = dates::now();

    // Reasons to distrust this message, most serious first: (a few words, a full sentence).
    let mut reasons: Vec<(String, String)> = Vec::new();
    if store.on("phishing_warnings") {
        reasons.extend(
            auth_problem(m.auth.as_deref(), auth_server.as_deref())
                .map(|r| ("Sender not confirmed".to_string(), r)),
        );
        reasons.extend(
            name_problem(&m.from_name, &m.from_address)
                .map(|r| ("Sender name does not match the address".to_string(), r)),
        );
        if let Some(c) = &cleaned {
            reasons.extend(c.mismatches.iter().take(3).map(|(shown, goes)| {
                (
                    "Misleading link".to_string(),
                    tf(
                        "A link shows \"{{shown}}\" but leads to {{goes}}.",
                        &[("shown", shown), ("goes", goes)],
                    ),
                )
            }));
            reasons.extend(
                c.look_alikes.iter().take(3).map(|name| ("Look-alike link".to_string(), tf("A link leads to {{name}}, a name that uses look-alike letters from another alphabet.", &[("name", name)]))),
            );
        }
    }

    let summary = m.summary.clone();
    let more_items = Callback::new(move |_| {
        let Some(m) = store.detail.get_untracked() else {
            return Vec::new();
        };
        let s = &m.summary;
        // The right-click menu already knows how to do these; borrow them by name.
        let wanted = [t("Block sender"), t("View source"), t("Save as file…")];
        let borrowed: Vec<MenuItem> = message_menu(store, s)
            .into_iter()
            .filter(|i| i.label().is_some_and(|l| wanted.iter().any(|w| w == l)))
            .collect();
        let (id, unread, flagged, pinned) = (s.id, s.unread, s.flagged, s.pinned);
        let mut items = vec![
            MenuItem::Sub {
                label: t("Move to"),
                icon: Some(icons::FOLDER_SHARE),
                items: move_items(store, s),
            },
            MenuItem::Categories {
                id,
                categories: s.categories.clone(),
            },
            MenuItem::Divider,
            MenuItem::action(
                t(if unread {
                    "Mark as read"
                } else {
                    "Mark as unread"
                }),
                Some(icons::MAIL_OPENED),
                move || store.set_flags(id, Some(!unread), None, None),
            ),
            MenuItem::action(
                t(if flagged { "Remove flag" } else { "Flag" }),
                Some(icons::FLAG),
                move || store.set_flags(id, None, Some(!flagged), None),
            ),
            MenuItem::action(
                t(if pinned { "Unpin" } else { "Pin" }),
                Some(icons::PIN),
                move || store.set_flags(id, None, None, Some(!pinned)),
            ),
            MenuItem::Divider,
        ];
        items.extend(borrowed);
        items
    });
    let flagged = move || store.detail.with(|d| d.as_ref().is_some_and(|d| d.flagged));
    let pinned = move || store.detail.with(|d| d.as_ref().is_some_and(|d| d.pinned));
    let categories = move || {
        store
            .detail
            .with(|d| d.as_ref().map(|d| d.categories.clone()).unwrap_or_default())
    };
    let thread_hidden = move || store.setting("thread_collapsed").as_deref() == Some("yes");
    let confirmed = sender_confirmed(m.auth.as_deref(), auth_server.as_deref());
    let when = long_time(&dates::from_seconds(m.date), &now);
    // "today 15:05" reads better after "to …, cc …".
    let when = ["Today", "Yesterday", "Oggi", "Ieri"]
        .iter()
        .find_map(|w| {
            when.strip_prefix(w)
                .map(|rest| format!("{}{rest}", w.to_lowercase()))
        })
        .unwrap_or(when);
    let to_line = format!(
        "{} {}{} · {when}",
        t("to"),
        if m.to.is_empty() {
            t("undisclosed recipients")
        } else {
            m.to.clone()
        },
        if m.cc.is_empty() {
            String::new()
        } else {
            format!(", {} {}", t("cc"), m.cc)
        }
    );
    let html_note = cleaned
        .as_ref()
        .and_then(|c| tracker_note(c.pixels, c.links));
    let body_html = cleaned
        .as_ref()
        .map(|c| c.html.clone())
        .or_else(|| m.html.clone());
    let sender = m.from_address.clone();
    let reply_to = if m.from_name.is_empty() {
        m.from_address.clone()
    } else {
        m.from_name.clone()
    };

    view! {
        <section class="reading" node_ref=scroller aria-label=t("Reading pane")>
            <div class="scroll-body">
            // Filing and answering on the left; everything else under "More".
            <div class="message-tools" role="toolbar" aria-label=t("Message actions")>
                // Shown only in a narrow window, where the message hides the list.
                <IconButton label=t("Back") icon=icons::ARROW_LEFT class="back-to-list" on_click=move |_| store.close_message() />
                <IconButton label=t("Archive") icon=icons::ARCHIVE on_click=move |_| store.move_messages(vec![id], MoveTarget::Role("archive")) />
                <IconButton label=t("Delete") icon=icons::TRASH on_click=move |_| store.delete_messages(vec![id]) />
                <Menu label=t("Snooze") icon=icons::CLOCK items=Callback::new(move |_| snooze_items(store, id)) />
                // Answering: everyone, the sender, or someone else. A draft is not answered.
                {(!is_draft).then(|| view! {
                    <IconButton label=t("Reply all") icon=icons::ARROW_BACK_UP_DOUBLE on_click=move |_| store.reply(ReplyKind::ReplyAll, String::new()) />
                    <IconButton label=t("Reply") icon=icons::ARROW_BACK_UP on_click=move |_| {
                        // Jump to the reply box at the bottom and start typing there.
                        if let Some(b) = crate::dom::by_id("quick-reply") {
                            let options = web_sys::ScrollIntoViewOptions::new();
                            options.set_block(web_sys::ScrollLogicalPosition::Nearest);
                            b.scroll_into_view_with_scroll_into_view_options(&options);
                            let _ = b.focus();
                        }
                    } />
                })}
                <IconButton label=t("Forward") icon=icons::ARROW_FORWARD_UP on_click=move |_| store.reply(ReplyKind::Forward, String::new()) />
                // Flag and pin show here only while set, so they can be cleared with one click.
                <Show when=flagged>
                    <IconButton label=t("Remove flag") icon=icons::FLAG active=true on_click=move |_| store.set_flags(id, None, Some(false), None) />
                </Show>
                <Show when=pinned>
                    <IconButton label=t("Unpin") icon=icons::PIN active=true on_click=move |_| store.set_flags(id, None, None, Some(false)) />
                </Show>
                <div class="push row">
                    <Menu label=t("More actions") icon=icons::DOTS align_right=true items=more_items />
                </div>
            </div>

            <h1 class="selectable subject">
                {move || view! { <Marked text=subject_or_none(&summary.subject) query=query() /> }}
                {move || categories().into_iter().map(|c| view! { <CategoryDot name=c /> }).collect_view()}
            </h1>

            // The whole conversation, oldest first. The list stays put while you move through it.
            <Show when=move || store.thread.with(|t| t.len() > 1)>
                <div class="thread" aria-label=t("Conversation")>
                    <button type="button" class="thread-toggle" aria-expanded=move || (!thread_hidden()).to_string() on:click=move |_| {
                        store.set_setting("thread_collapsed", if thread_hidden() { "no" } else { "yes" })
                    }>
                        <Icon icon=if thread_hidden() { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN } size=14 />
                        {move || tf("{{count}} messages in this conversation", &[("count", &store.thread.with(Vec::len).to_string())])}
                    </button>
                    <Show when=move || !thread_hidden()>
                        <For each=move || store.thread.get() key=|t| (t.id, t.unread) let:other>
                            {
                                let other_id = other.id;
                                let current = move || store.message_id.get() == Some(other_id);
                                view! {
                                    <button type="button" aria-current=move || current().to_string() class=move || if current() { "thread-row selected" } else { "thread-row" } on:click=move |_| {
                                        if !current() {
                                            store.select_message(other_id, SelectMode::Single)
                                        }
                                    }>
                                        <span class=if other.unread { "thread-from truncate bold" } else { "thread-from truncate" }>{other.from_name.clone()}</span>
                                        <span class="grow truncate muted">{if other.preview.is_empty() { other.subject.clone() } else { other.preview.clone() }}</span>
                                        <span class="small faint">{format!("{} · {}", other.folder_name, short_time(&dates::from_seconds(other.date), &dates::now()))}</span>
                                    </button>
                                }
                            }
                        </For>
                    </Show>
                </div>
            </Show>

            <div class="sender-line">
                <Avatar name=m.from_name.clone() address=m.from_address.clone() auth=m.auth.clone().unwrap_or_default() account_id=m.account_id />
                <div class="grow">
                    <div class="selectable truncate">
                        {(m.from_address != m.from_name).then(|| view! { <span>{m.from_name.clone()}" "</span> })}
                        <SenderAddress address=m.from_address.clone() message_id=id account_id=m.account_id />
                    </div>
                    <div class="truncate small faint">{to_line}</div>
                </div>
                {is_draft.then(|| view! {
                    <Button primary=true on_click=Callback::new(move |_| store.edit_draft())>
                        <Icon icon=icons::PENCIL />
                        {t("Edit draft")}
                    </Button>
                })}
            </div>

            {(!reasons.is_empty()).then(|| view! { <Warning id=id reasons=reasons /> })}
            {match (&m.unsubscribe, is_draft) {
                (Some(kind), false) => Some(view! { <Unsubscribe sender=m.from_name.clone() kind=kind.clone() to=m.unsubscribe_to.clone().unwrap_or_else(|| t("the sender")) /> }),
                _ => None,
            }}

            {match body_html {
                Some(html) => view! { <HtmlBody html=html sender=sender confirmed=confirmed /> }.into_any(),
                None => {
                    let plain = m.plain.clone();
                    view! { <div class="selectable plain-body">{move || view! { <PlainText text=plain.clone() query=query() /> }}</div> }.into_any()
                }
            }}

            {(!m.attachments.is_empty()).then(|| view! {
                <div class="attachments">
                    {m.attachments.iter().enumerate().map(|(i, a)| view! { <AttachmentChip id=id index=i name=a.name.clone() size=a.size /> }).collect_view()}
                </div>
            })}

            // What was removed from the message, said after it and before the reply box.
            {html_note.map(|n| view! { <p class="small faint pad-x privacy-note">{n}</p> })}

            {(!is_draft).then(|| view! { <QuickReply to=reply_to /> })}
            </div>
        </section>
    }
}

#[component]
pub fn ReadingPane() -> impl IntoView {
    let store = use_store();
    // Each branch depends on a yes-or-no, so typing in the composer or changing a flag
    // never redraws the whole pane.
    let composing = Memo::new(move |_| store.draft.with(Option::is_some));
    let has_detail = Memo::new(move |_| store.detail.with(Option::is_some));
    let selected_count = Memo::new(move |_| store.selected.with(Vec::len));
    let no_accounts = Memo::new(move |_| store.ready.get() && store.accounts.with(Vec::is_empty));
    move || {
        if composing.get() {
            // A different draft starts the composer afresh.
            let generation = store.draft_generation.get();
            return view! { {move || { let _ = generation; view! { <Composer /> } }} }.into_any();
        }
        if no_accounts.get() {
            return view! {
                <Centered>
                    <Icon icon=icons::MAIL size=36 stroke=1.25 />
                    <p class="big">{t("Add your first account")}</p>
                    <p>{t("emails keeps your mail on this computer and in sync with your mail server.")}</p>
                    <Button primary=true on_click=Callback::new(move |_| store.open_dialog(Some(Dialog::AddAccount), None))>{t("Add account")}</Button>
                </Centered>
            }
            .into_any();
        }
        let selected = selected_count.get();
        if selected > 1 {
            return view! {
                <Centered>
                    <p class="big">{tf("{{count}} messages selected", &[("count", &selected.to_string())])}</p>
                    <div class="row gap">
                        <Button on_click=Callback::new(move |_| store.move_messages(store.targets(), MoveTarget::Role("archive")))>
                            <Icon icon=icons::ARCHIVE />
                            {t("Archive")}
                        </Button>
                        <Button on_click=Callback::new(move |_| store.delete_messages(store.targets()))>
                            <Icon icon=icons::TRASH />
                            {t("Delete")}
                        </Button>
                        <Button on_click=Callback::new(move |_| store.targets().into_iter().for_each(|id| store.set_flags(id, Some(false), None, None)))>
                            <Icon icon=icons::MAIL_OPENED />
                            {t("Mark as read")}
                        </Button>
                    </div>
                    <p>{t("Drag the selection onto a folder to move it.")}</p>
                </Centered>
            }
            .into_any();
        }
        if let (Some(error), Some(id)) = (store.detail_error.get(), store.message_id.get()) {
            return view! {
                <Centered>
                    <Icon icon=icons::ALERT_CIRCLE size=36 stroke=1.25 class="danger" />
                    <p>{t("This message couldn't be loaded.")}</p>
                    <p class="selectable narrow">{error}</p>
                    <Button on_click=Callback::new(move |_| store.select_message(id, SelectMode::Single))>{t("Try again")}</Button>
                </Centered>
            }
            .into_any();
        }
        // Redraw the message only when another one opens or its text arrives; flags
        // and categories update in place.
        match has_detail.get() {
            true => view! { <OpenMessage /> }.into_any(),
            false => view! {
                <Centered>
                    <Icon icon=icons::MAIL size=64 stroke=1.0 />
                    <p class="hint-big">{if store.message_id.get().is_none() { t("Select a message to read it") } else { t("Loading…") }}</p>
                </Centered>
            }
            .into_any(),
        }
    }
}

/// The open message, redrawn only when a different message (or its text) arrives.
#[component]
fn OpenMessage() -> impl IntoView {
    let store = use_store();
    let key = Memo::new(move |_| {
        store
            .detail
            .with(|d| d.as_ref().map(|d| (d.id, d.html.clone(), d.plain.clone())))
    });
    move || {
        let _ = key.get();
        let _ = crate::i18n::language();
        untrack(|| store.detail.get()).map(|m| view! { <Message m=m /> })
    }
}
