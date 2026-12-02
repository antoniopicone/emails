//! Writing a message: recipients with suggestions, the text, attachments, signature,
//! and sending now, later or at a chosen time. Drafts are saved as you type.

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::components::{file_size, modifier, value_of, Button, IconButton, Menu, MenuItem};
use crate::i18n::{t, tf};
use crate::icons::{self, Icon};
use crate::model::{Contact, Draft, ForwardItem};
use crate::rich_text::RichText;
use crate::signature::signature_html;
use crate::store::use_store;

/// Text after the last comma or semicolon: the recipient being typed.
pub fn last_token(value: &str) -> String {
    value
        .rsplit([',', ';'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Replace the recipient being typed with a chosen contact.
pub fn complete_with(value: &str, contact: &Contact) -> String {
    let typed = value.rsplit([',', ';']).next().unwrap_or_default().len();
    let done = &value[..value.len() - typed];
    let entry = if contact.name.is_empty() {
        contact.address.clone()
    } else {
        format!(
            "{} <{}>",
            contact.name.replace([',', ';', '<', '>', '"'], " ").trim(),
            contact.address
        )
    };
    let space = if !done.is_empty() && !done.ends_with(' ') {
        " "
    } else {
        ""
    };
    format!("{done}{space}{entry}, ")
}

#[component]
fn Recipients(
    name: String,
    value: RwSignal<String>,
    #[prop(into)] on_edit: Callback<()>,
    #[prop(optional)] autofocus: bool,
) -> impl IntoView {
    let suggestions: RwSignal<Vec<Contact>> = RwSignal::new(Vec::new());
    let focused = RwSignal::new(false);
    let asked = StoredValue::new(0u64);
    let token = Memo::new(move |_| last_token(&value.get()));
    Effect::new(move |_| {
        let typed = token.get();
        let request = asked.get_value() + 1;
        asked.set_value(request);
        if typed.chars().count() < 2 || typed.contains('>') {
            suggestions.set(Vec::new());
            return;
        }
        spawn_local(async move {
            let found = api::suggest_contacts(&typed).await.unwrap_or_default();
            if asked.get_value() == request {
                suggestions.set(found);
            }
        });
    });
    let placeholder = (name == t("To")).then_some("name@company.com");
    let list_label = tf("{{name}} suggestions", &[("name", &name)]);
    view! {
        <label class="field relative">
            <span class="field-label">{name}</span>
            <input
                prop:value=move || value.get()
                on:input=move |e| {
                    value.set(value_of(&e));
                    on_edit.run(());
                }
                on:focus=move |_| focused.set(true)
                on:blur=move |_| {
                    let _ = set_timeout_with_handle(move || focused.set(false), std::time::Duration::from_millis(150));
                }
                placeholder=placeholder
                class="field-input"
                autofocus=autofocus
                autocomplete="off"
                spellcheck="false"
            />
            <Show when=move || focused.get() && !suggestions.with(Vec::is_empty)>
                <div class="popup suggestions" role="listbox" aria-label=list_label.clone()>
                    <For each=move || suggestions.get() key=|c| c.address.clone() let:c>
                        {
                            let contact = c.clone();
                            view! {
                                <button
                                    type="button"
                                    role="option"
                                    aria-selected="false"
                                    class="suggestion"
                                    // Act before the input loses focus and the list closes.
                                    on:mousedown=move |e: ev::MouseEvent| {
                                        e.prevent_default();
                                        value.set(complete_with(&value.get_untracked(), &contact));
                                        suggestions.set(Vec::new());
                                        on_edit.run(());
                                    }
                                >
                                    <span>{if c.name.is_empty() { c.address.clone() } else { c.name.clone() }}</span>
                                    {(!c.name.is_empty()).then(|| view! { <span class="small muted">{c.address.clone()}</span> })}
                                </button>
                            }
                        }
                    </For>
                </div>
            </Show>
        </label>
    }
}

/// Unix seconds for the next `weekday` (0 = Sunday; None = tomorrow) at 8:00.
fn morning(weekday: Option<u32>) -> i64 {
    let now = js_sys::Date::new_0();
    let mut day = 1;
    loop {
        let d = js_sys::Date::new_with_year_month_day_hr_min_sec(
            now.get_full_year(),
            now.get_month() as i32,
            now.get_date() as i32 + day,
            8,
            0,
            0,
        );
        if weekday.is_none_or(|w| d.get_day() == w) {
            return (d.get_time() / 1000.0) as i64;
        }
        day += 1;
    }
}

/// Saving state that lives as long as the composer: kept outside signals, nothing draws it.
#[derive(Default)]
struct Saving {
    draft_id: Option<i64>,
    /// Changed since the last save.
    dirty: bool,
    /// Sent or discarded: nothing more may be saved.
    done: bool,
    /// A save is running; another waits for it, so a new draft is never stored twice.
    running: bool,
    timer: Option<TimeoutHandle>,
}

#[component]
pub fn Composer() -> impl IntoView {
    let store = use_store();
    let Some(draft) = store.draft.get_untracked() else {
        return ().into_any();
    };
    let account_id = RwSignal::new(draft.account_id);
    let to = RwSignal::new(draft.to.clone());
    let cc = RwSignal::new(draft.cc.clone());
    let bcc = RwSignal::new(draft.bcc.clone());
    let show_copies = RwSignal::new(!draft.cc.is_empty() || !draft.bcc.is_empty());
    let subject = RwSignal::new(draft.subject.clone());
    let files = RwSignal::new(draft.attachments.clone());
    // Attachments of the message being forwarded; they travel along unless removed here.
    let forwarded: RwSignal<Vec<ForwardItem>> = RwSignal::new(
        draft
            .forwarded
            .as_ref()
            .map(|f| f.items.clone())
            .unwrap_or_default(),
    );
    let error = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let later = RwSignal::new(String::new());
    let saved = RwSignal::new(draft.id.is_some());
    let html = StoredValue::new(crate::rich_text::clean_html(&draft.html));
    let saving = StoredValue::new_local(Saving {
        draft_id: draft.id,
        ..Default::default()
    });
    let original = StoredValue::new(draft.clone());

    // The account's default signature for this kind of message; the user can switch.
    let is_reply = draft.is_reply;
    let default_signature = Memo::new(move |_| {
        let account = account_id.get();
        store.signature_defaults.with(|d| {
            d.iter().find(|x| x.account_id == account).and_then(|x| {
                if is_reply {
                    x.reply_id
                } else {
                    x.new_id
                }
            })
        })
    });
    let signature_id: RwSignal<Option<i64>> = RwSignal::new(default_signature.get_untracked());
    Effect::new(move |_| signature_id.set(default_signature.get()));
    let signature = Memo::new(move |_| {
        let id = signature_id.get();
        store
            .signatures
            .with(|s| s.iter().find(|x| Some(x.id) == id).cloned())
    });

    let snapshot = move || -> Draft {
        let base = original.get_value();
        Draft {
            id: saving.with_value(|s| s.draft_id),
            account_id: account_id.get_untracked(),
            to: to.get_untracked(),
            cc: cc.get_untracked(),
            bcc: bcc.get_untracked(),
            subject: subject.get_untracked(),
            html: html.get_value(),
            attachments: files.get_untracked(),
            forwarded: base.forwarded.clone().map(|f| crate::model::Forwarded {
                items: forwarded.get_untracked(),
                ..f
            }),
            ..base
        }
    };

    /// Save now if anything changed, one save at a time.
    fn flush(
        store: crate::store::Store,
        saving: StoredValue<Saving, LocalStorage>,
        saved: RwSignal<bool>,
        snapshot: impl Fn() -> Draft + Copy + 'static,
    ) {
        saving.update_value(|s| {
            if let Some(timer) = s.timer.take() {
                timer.clear();
            }
        });
        let go = saving.with_value(|s| s.dirty && !s.done && !s.running);
        if !go {
            return;
        }
        saving.update_value(|s| {
            s.dirty = false;
            s.running = true;
        });
        let draft = snapshot();
        spawn_local(async move {
            match store.save_draft(draft).await {
                Ok(id) => {
                    saving.update_value(|s| s.draft_id = Some(id));
                    saved.set(true);
                }
                Err(e) => web_sys::console::error_1(&format!("save_draft failed: {e}").into()),
            }
            saving.update_value(|s| s.running = false);
            // Typing during the save: store that too.
            if saving.with_value(|s| s.dirty && !s.done) {
                flush(store, saving, saved, snapshot);
            }
        });
    }

    // Note a change; the draft is saved shortly after the user stops typing.
    let touch = move || {
        saved.set(false);
        let handle = set_timeout_with_handle(
            move || flush(store, saving, saved, snapshot),
            std::time::Duration::from_millis(1500),
        )
        .ok();
        saving.update_value(|s| {
            s.dirty = true;
            if let Some(old) = std::mem::replace(&mut s.timer, handle) {
                old.clear();
            }
        });
    };
    let edited = Callback::new(move |_| touch());

    // Opening another message or folder closes the composer: keep what was written.
    on_cleanup(move || {
        if saving
            .try_with_value(|s| s.dirty && !s.done)
            .unwrap_or(false)
        {
            let draft = snapshot();
            spawn_local(async move {
                let _ = store.save_draft(draft).await;
            });
        }
    });

    let submit = move |send_at: Option<i64>| {
        if busy.get_untracked() {
            return;
        }
        if [to, cc, bcc]
            .iter()
            .all(|f| f.with_untracked(|v| v.trim().is_empty()))
        {
            return error.set(t("Add at least one recipient."));
        }
        error.set(String::new());
        busy.set(true);
        saving.update_value(|s| {
            s.done = true;
            if let Some(timer) = s.timer.take() {
                timer.clear();
            }
        });
        spawn_local(async move {
            // Wait for a save that is under way, so its draft is the one removed after sending.
            while saving.with_value(|s| s.running) {
                gloo_sleep(50).await;
            }
            if let Err(e) = store
                .send(snapshot(), signature.get_untracked(), send_at)
                .await
            {
                saving.update_value(|s| s.done = false);
                error.set(e);
                busy.set(false);
            }
        });
    };

    let discard = move || {
        saving.update_value(|s| {
            s.done = true;
            if let Some(timer) = s.timer.take() {
                timer.clear();
            }
        });
        spawn_local(async move {
            while saving.with_value(|s| s.running) {
                gloo_sleep(50).await;
            }
            if let Some(id) = saving.with_value(|s| s.draft_id) {
                store.delete_draft(id);
            }
            store.close_compose();
        });
    };

    let attach = move || {
        spawn_local(async move {
            match api::pick_files().await {
                Ok(picked) => {
                    files.update(|f| {
                        for p in picked {
                            if !f.contains(&p) {
                                f.push(p);
                            }
                        }
                    });
                    touch();
                }
                Err(e) => error.set(e),
            }
        });
    };

    let to_empty = draft.to.is_empty();
    let has_quote = !draft.quote.is_empty();
    view! {
        <section class="reading composer" aria-label=t("New message") on:keydown=move |e: ev::KeyboardEvent| if modifier(&e) && e.key() == "Enter" { submit(None) }>
            <div class="composer-bar">
                <Button primary=true on_click=Callback::new(move |_| submit(None))>
                    <Icon icon=icons::SEND />
                    {move || if busy.get() { t("Sending…") } else { t("Send") }}
                </Button>
                <Menu
                    label=t("Send later")
                    icon=icons::CLOCK
                    items=Callback::new(move |_| vec![
                        MenuItem::action(t("Tomorrow at 8:00"), None, move || submit(Some(morning(None)))),
                        MenuItem::action(t("Monday at 8:00"), None, move || submit(Some(morning(Some(1))))),
                    ])
                />
                <input type="datetime-local" class="date-box" aria-label=t("Send at a chosen time") prop:value=move || later.get() on:input=move |e| later.set(value_of(&e)) />
                <Show when=move || !later.with(String::is_empty)>
                    <Button class="small-btn" on_click=Callback::new(move |_| {
                        let at = js_sys::Date::new(&later.get_untracked().into()).get_time();
                        if at.is_nan() || at <= js_sys::Date::now() {
                            error.set(t("Choose a time in the future."));
                        } else {
                            submit(Some((at / 1000.0) as i64));
                        }
                    })>
                        {t("Schedule")}
                    </Button>
                </Show>
                <span class="small faint push" role="status">{move || if saved.get() { t("Draft saved") } else { String::new() }}</span>
                <IconButton label=t("Discard draft") icon=icons::TRASH size=20 on_click=move |_| discard() />
            </div>

            <label class="field">
                <span class="field-label">{t("From")}</span>
                <select class="field-input" on:change=move |e| {
                    if let Ok(id) = value_of(&e).parse() {
                        account_id.set(id);
                        touch();
                    }
                }>
                    <For each=move || store.accounts.get() key=|a| a.id let:a>
                        <option value=a.id.to_string() selected=move || account_id.get() == a.id>{a.address.clone()}</option>
                    </For>
                </select>
                <Show when=move || !show_copies.get()>
                    <button type="button" class="text-btn" on:click=move |_| show_copies.set(true)>{t("Cc Bcc")}</button>
                </Show>
            </label>
            <Recipients name=t("To") value=to on_edit=edited autofocus=to_empty />
            <Show when=move || show_copies.get()>
                <Recipients name=t("Cc") value=cc on_edit=edited />
                <Recipients name=t("Bcc") value=bcc on_edit=edited />
            </Show>
            <label class="field">
                <span class="field-label">{t("Subject")}</span>
                <input class="field-input" prop:value=move || subject.get() on:input=move |e| {
                    subject.set(value_of(&e));
                    touch();
                } />
            </label>

            <Show when=move || !error.with(String::is_empty)>
                <p class="selectable form-error" role="alert">{move || error.get()}</p>
            </Show>

            <RichText
                class="composer-text"
                label=t("Message")
                initial=draft.html.clone()
                autofocus=!to_empty
                on_change=Callback::new(move |value: String| {
                    // The editor also reports its starting text.
                    if html.with_value(|h| *h != value) {
                        html.set_value(value);
                        touch();
                    }
                })
                toolbar_end=std::sync::Arc::new(move || view! {
                    <button type="button" class="tool-text" on:click=move |_| attach()>
                        <Icon icon=icons::PAPERCLIP size=16 />
                        {t("Attach")}
                    </button>
                    <label class="tool-text">
                        <Icon icon=icons::SIGNATURE size=16 />
                        <select class="plain-select" aria-label=t("Signature") on:change=move |e| signature_id.set(value_of(&e).parse().ok())>
                            <option value="" selected=move || signature_id.get().is_none()>{t("No signature")}</option>
                            <For each=move || store.signatures.get() key=|s| (s.id, s.name.clone()) let:s>
                                <option value=s.id.to_string() selected=move || signature_id.get() == Some(s.id)>{s.name.clone()}</option>
                            </For>
                        </select>
                    </label>
                }.into_any())
            />

            // The signature was cleaned by the engine when it was saved.
            {move || signature.get().map(|s| view! { <div class="rich selectable signature-preview" inner_html=signature_html(&s, None)></div> })}
            {has_quote.then(|| view! { <p class="small faint">{t("The original message is included below your text.")}</p> })}
            <Show when=move || !files.with(Vec::is_empty) || !forwarded.with(Vec::is_empty)>
                <div class="attachments">
                    <For each=move || forwarded.get() key=|i| i.index let:item>
                        {
                            let index = item.index;
                            view! {
                                <span class="attached" title=t("From the forwarded message")>
                                    <Icon icon=icons::PAPERCLIP size=15 />
                                    {item.name.clone()}
                                    <span class="small faint">{file_size(item.size)}</span>
                                    <IconButton label=tf("Remove {{name}}", &[("name", &item.name)]) icon=icons::X size=14 class="tiny" on_click=move |_| {
                                        forwarded.update(|all| all.retain(|x| x.index != index));
                                        touch();
                                    } />
                                </span>
                            }
                        }
                    </For>
                    <For each=move || files.get() key=|p| p.clone() let:path>
                        {
                            let (open_path, remove_path) = (path.clone(), path.clone());
                            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
                            view! {
                                <span class="attached" title=path.clone()>
                                    <button type="button" class="attached-open" title=tf("Open {{name}}", &[("name", &path)]) on:click=move |_| {
                                        let p = open_path.clone();
                                        spawn_local(async move {
                                            if let Err(e) = api::open_picked_file(&p).await {
                                                error.set(e);
                                            }
                                        });
                                    }>
                                        <Icon icon=icons::PAPERCLIP size=15 />
                                        {name}
                                    </button>
                                    <IconButton label=t("Remove attachment") icon=icons::X size=14 class="tiny" on_click=move |_| {
                                        let p = remove_path.clone();
                                        files.update(|f| f.retain(|x| *x != p));
                                        touch();
                                    } />
                                </span>
                            }
                        }
                    </For>
                </div>
            </Show>
        </section>
    }
    .into_any()
}

/// Wait without blocking the interface.
async fn gloo_sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_the_recipient_being_typed() {
        let c = Contact {
            name: "Ann, Smith".into(),
            address: "ann@x.example".into(),
        };
        assert_eq!(last_token("bob@y.example, an"), "an");
        assert_eq!(
            complete_with("bob@y.example, an", &c),
            "bob@y.example, Ann  Smith <ann@x.example>, "
        );
        assert_eq!(
            complete_with(
                "an",
                &Contact {
                    name: String::new(),
                    address: "ann@x.example".into()
                }
            ),
            "ann@x.example, "
        );
    }
}
