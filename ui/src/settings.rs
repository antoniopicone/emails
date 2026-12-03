//! Settings: accounts, signatures, mail, sync, appearance, privacy, rules and more.

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use crate::api;
use crate::components::{value_of, Button, Chip, IconButton, CATEGORIES};
use crate::folder_pane::status_text;
use crate::html_body::image_senders;
use crate::i18n::{self, t, tf};
use crate::icons::{self, Icon, IconData};
use crate::model::{Rule, Signature, SignatureDefaults};
use crate::rich_text::{clean_html, RichText};
use crate::signature::signature_html;
use crate::store::{use_store, Dialog};

/// Text sizes offered, in pixels.
pub const TEXT_SIZES: &[(&str, &str)] = &[
    ("14", "Small"),
    ("15", "Medium"),
    ("16", "Large"),
    ("17", "Larger"),
];

const PAGES: &[(&str, &str, IconData)] = &[
    ("accounts", "Accounts", icons::USER_CIRCLE),
    ("signatures", "Signatures", icons::SIGNATURE),
    ("mail", "Mail", icons::MAIL),
    ("sync", "Sync and storage", icons::CLOUD_DOWNLOAD),
    ("appearance", "Appearance", icons::PALETTE),
    ("privacy", "Privacy", icons::SHIELD_LOCK),
    ("rules", "Rules", icons::FILTER),
    ("notifications", "Notifications", icons::BELL),
    ("startup", "Startup and tray", icons::POWER),
    ("about", "About", icons::INFO_CIRCLE),
];

#[component]
fn Problem(text: RwSignal<String>) -> impl IntoView {
    view! {
        <Show when=move || !text.with(String::is_empty)>
            <p class="selectable form-error top-gap" role="alert">{move || text.get()}</p>
        </Show>
    }
}

/// A row of chips for one setting. `default` is what an unset setting means.
#[component]
fn Options(
    label: String,
    key: &'static str,
    default: &'static str,
    options: Vec<(&'static str, String)>,
    #[prop(optional)] on_means_not_off: bool,
) -> impl IntoView {
    let store = use_store();
    let value = move || {
        let v = store.setting(key);
        if on_means_not_off {
            if v.as_deref() == Some("off") {
                "off".to_string()
            } else {
                "on".to_string()
            }
        } else {
            v.unwrap_or_else(|| default.to_string())
        }
    };
    view! {
        <div class="option-group">
            <div class="caption">{label.clone()}</div>
            <div class="row gap wrap" role="radiogroup" aria-label=label>
                {options
                    .into_iter()
                    .map(|(v, text)| view! { <Chip on=Signal::derive(move || value() == v) on_click=move || store.set_setting(key, v)>{text}</Chip> })
                    .collect_view()}
            </div>
        </div>
    }
}

fn on_off() -> Vec<(&'static str, String)> {
    vec![("on", t("On")), ("off", t("Off"))]
}

#[component]
fn Note(text: &'static str) -> impl IntoView {
    view! { <p class="note">{t(text)}</p> }
}

// ---------- accounts ----------

#[component]
fn Accounts() -> impl IntoView {
    let store = use_store();
    let confirm: RwSignal<Option<i64>> = RwSignal::new(None);
    let removing: RwSignal<Option<i64>> = RwSignal::new(None);
    let error = RwSignal::new(String::new());
    let dragged: RwSignal<Option<i64>> = RwSignal::new(None);
    let over: RwSignal<Option<i64>> = RwSignal::new(None);
    // The account being edited, with what its two fields hold.
    let editing: RwSignal<Option<i64>> = RwSignal::new(None);
    let label_text = RwSignal::new(String::new());
    let name_text = RwSignal::new(String::new());
    let saving = RwSignal::new(false);
    let save = move |id: i64| {
        error.set(String::new());
        saving.set(true);
        spawn_local(async move {
            match api::update_account(id, name_text.get_untracked().trim(), label_text.get_untracked().trim()).await {
                Ok(()) => {
                    editing.set(None);
                    store.refresh().await;
                }
                Err(e) => error.set(e),
            }
            saving.set(false);
        });
    };

    let remove = move |id: i64| {
        error.set(String::new());
        removing.set(Some(id));
        spawn_local(async move {
            match api::remove_account(id).await {
                Ok(()) => {
                    confirm.set(None);
                    store.refresh().await;
                }
                Err(e) => error.set(e),
            }
            removing.set(None);
        });
    };
    // Reordering: drag a row by its handle, or focus the handle and press up or down.
    let reorder = move |id: i64, to: i64| {
        let mut next = store.accounts.get_untracked();
        let Some(from) = next.iter().position(|a| a.id == id) else {
            return;
        };
        if to < 0 || to as usize >= next.len() || to as usize == from {
            return;
        }
        let account = next.remove(from);
        next.insert(to as usize, account);
        let ids: Vec<i64> = next.iter().map(|a| a.id).collect();
        store.accounts.set(next); // show it at once; the engine follows
        error.set(String::new());
        spawn_local(async move {
            if let Err(e) = api::reorder_accounts(&ids).await {
                error.set(e);
            }
            store.refresh().await;
        });
    };
    let many = move || store.accounts.with(|a| a.len() > 1);
    let rows = move || {
        store
            .accounts
            .get()
            .into_iter()
            .enumerate()
            .collect::<Vec<_>>()
    };

    view! {
        <For each=rows key=|item| (item.0, item.1.id, item.1.auth_server.clone(), item.1.label.clone(), item.1.display_name.clone()) let:item>
            {
                let (index, a) = item;
                let id = a.id;
                let kind = match a.kind.as_str() {
                    "gmail" => "Google",
                    "outlook" => "Outlook",
                    _ => "IMAP",
                };
                let address = a.address.clone();
                let (label, display_name) = (a.label.clone(), a.display_name.clone());
                view! {
                    <div
                        class=move || format!("account-row {} {}", if over.get() == Some(id) && dragged.get() != Some(id) { "over" } else { "" }, if dragged.get() == Some(id) { "dragging" } else { "" })
                        on:dragover=move |e: ev::DragEvent| {
                            if dragged.get_untracked().is_some() {
                                e.prevent_default();
                                over.set(Some(id));
                            }
                        }
                        on:drop=move |e: ev::DragEvent| {
                            e.prevent_default();
                            if let Some(d) = dragged.get_untracked() {
                                reorder(d, index as i64);
                            }
                            dragged.set(None);
                            over.set(None);
                        }
                    >
                        <Show when=many>
                            <button
                                type="button"
                                draggable="true"
                                class="grip"
                                aria-label=tf("Move {{address}}. Drag it, or press the up or down arrow.", &[("address", &address)])
                                title=t("Drag to reorder")
                                on:dragstart={
                                    let address = address.clone();
                                    move |e: ev::DragEvent| {
                                        if let Some(d) = e.data_transfer() {
                                            d.set_effect_allowed("move");
                                            let _ = d.set_data("text/plain", &address);
                                        }
                                        dragged.set(Some(id));
                                    }
                                }
                                on:dragend=move |_| {
                                    dragged.set(None);
                                    over.set(None);
                                }
                                on:keydown=move |e: ev::KeyboardEvent| {
                                    let step = match e.key().as_str() {
                                        "ArrowUp" => -1,
                                        "ArrowDown" => 1,
                                        _ => return,
                                    };
                                    e.prevent_default();
                                    reorder(id, index as i64 + step);
                                }
                            >
                                <Icon icon=icons::GRIP_VERTICAL size=16 />
                            </button>
                        </Show>
                        <div class="grow">
                            <div class="selectable truncate">
                                {(!label.is_empty()).then(|| view! { <span class="account-tag">{label.clone()}</span> })}
                                {a.address.clone()}
                            </div>
                            <div class="truncate small muted">
                                {kind}
                                {move || store.progress.with(|p| p.get(&id).map(|p| format!(" · {}", status_text(Some(p)))))}
                            </div>
                            <div class="truncate small muted" title=t("Senders are confirmed only by this server's checks. It is learned from nearly all of the account's mail, or known for Gmail.")>
                                {match &a.auth_server {
                                    Some(server) => tf("Sender checks by {{server}}", &[("server", server)]),
                                    None => t("Sender checks: still learning which server makes them"),
                                }}
                            </div>
                        </div>
                        {
                            let (label, display_name) = (label.clone(), display_name.clone());
                            let name = a.address.clone();
                            view! {
                                <IconButton label=tf("Edit {{name}}", &[("name", &name)]) icon=icons::PENCIL size=18 on_click=move |_| {
                                    label_text.set(label.clone());
                                    name_text.set(display_name.clone());
                                    error.set(String::new());
                                    editing.set(if editing.get_untracked() == Some(id) { None } else { Some(id) });
                                } />
                            }
                        }
                        {move || {
                            if removing.get() == Some(id) {
                                view! { <span class="small muted" role="status">{t("Removing…")}</span> }.into_any()
                            } else if confirm.get() == Some(id) {
                                view! {
                                    <span class="small muted">{t("Remove from this computer?")}</span>
                                    <Button class="small-btn danger" on_click=Callback::new(move |_| remove(id))>{t("Remove")}</Button>
                                    <Button class="small-btn" on_click=Callback::new(move |_| confirm.set(None))>{t("Keep")}</Button>
                                }
                                .into_any()
                            } else {
                                view! { <IconButton label=tf("Remove {{name}}", &[("name", &a.address)]) icon=icons::TRASH size=18 on_click=move |_| confirm.set(Some(id)) /> }.into_any()
                            }
                        }}
                    </div>
                    <Show when=move || editing.get() == Some(id)>
                        <form class="account-edit" on:submit=move |e: ev::SubmitEvent| {
                            e.prevent_default();
                            save(id);
                        }>
                            <label class="caption" for=format!("label-{id}")>{t("Label")}</label>
                            <input id=format!("label-{id}") type="text" class="box" maxlength="40" autocomplete="off" placeholder=t("Personal, University, Work…") prop:value=move || label_text.get() on:input=move |e| label_text.set(value_of(&e)) />
                            <p class="small faint">{t("Shown in the folder list in place of the address.")}</p>
                            <label class="caption top-gap-small" for=format!("name-{id}")>{t("Your name")}</label>
                            <input id=format!("name-{id}") type="text" class="box" maxlength="100" autocomplete="off" prop:value=move || name_text.get() on:input=move |e| name_text.set(value_of(&e)) />
                            <p class="small faint">{t("Recipients see this as the sender's name.")}</p>
                            <div class="row gap top-gap-small">
                                <button type="submit" class="btn btn-primary small-btn" disabled=move || saving.get()>{t("Save")}</button>
                                <Button class="small-btn" on_click=Callback::new(move |_| editing.set(None))>{t("Cancel")}</Button>
                            </div>
                        </form>
                    </Show>
                }
            }
        </For>
        <Show when=move || store.accounts.with(Vec::is_empty)>
            <p class="muted bottom-gap-small">{t("No accounts yet.")}</p>
        </Show>
        <Button primary=true on_click=Callback::new(move |_| store.open_dialog(Some(Dialog::AddAccount), None))>{t("Add account")}</Button>
        <p class="small faint top-gap-small">
            {move || many().then(|| format!("{} ", t("Drag an account by its dots to change the order here and in the folder list. In \"All inboxes\", new mail is written from the first account.")))}
            {t("Removing an account deletes its local copy and saved password. Nothing changes on the mail server.")}
        </p>
        <Problem text=error />

    }
}

// ---------- signatures ----------

/// Shrink a chosen picture so it adds little to every message. Returns a data URL.
async fn picture_from_file(file: web_sys::File, max_side: f64) -> Result<String, String> {
    let window = web_sys::window().ok_or("no window")?;
    let promise = window
        .create_image_bitmap_with_blob(&file)
        .map_err(|_| "no picture")?;
    let bitmap: web_sys::ImageBitmap = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|_| "no picture")?
        .unchecked_into();
    let (w, h) = (bitmap.width() as f64, bitmap.height() as f64);
    let scale = (max_side / w.max(h)).min(1.0);
    let canvas: web_sys::HtmlCanvasElement = crate::dom::document()
        .create_element("canvas")
        .map_err(|_| "no canvas")?
        .unchecked_into();
    canvas.set_width((w * scale).round() as u32);
    canvas.set_height((h * scale).round() as u32);
    let context: web_sys::CanvasRenderingContext2d = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .ok_or("no canvas")?
        .unchecked_into();
    context
        .draw_image_with_image_bitmap_and_dw_and_dh(
            &bitmap,
            0.0,
            0.0,
            canvas.width() as f64,
            canvas.height() as f64,
        )
        .map_err(|_| "no picture")?;
    // PNG keeps transparent logos; photos are much smaller as JPEG.
    let png = canvas
        .to_data_url_with_type("image/png")
        .map_err(|_| "no picture")?;
    if png.len() <= 150_000 {
        return Ok(png);
    }
    canvas
        .to_data_url_with_type_and_encoder_options("image/jpeg", &0.85.into())
        .map_err(|_| "no picture".into())
}

/// HTML without the differences that saving and the editor add themselves, for comparing.
fn shape(html: &str) -> String {
    let Some(doc) = crate::dom::parse(html) else {
        return html.to_string();
    };
    for a in crate::dom::all(&doc, "a") {
        for name in ["rel", "target", "class"] {
            let _ = a.remove_attribute(name);
        }
    }
    crate::dom::body_html(&doc)
}

#[component]
fn Signatures() -> impl IntoView {
    let store = use_store();
    let editing: RwSignal<Option<Signature>> =
        RwSignal::new(store.signatures.with_untracked(|s| s.first().cloned()));
    let editor_generation = RwSignal::new(0u32);
    let error = RwSignal::new(String::new());
    let saved = RwSignal::new(false);
    let dirty = StoredValue::new(false);
    let timer: StoredValue<Option<TimeoutHandle>> = StoredValue::new(None);

    // Writes run one after another, through a little queue.
    let run =
        move |work: std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>>>>| {
            spawn_local(async move {
                match work.await {
                    Ok(()) => {
                        error.set(String::new());
                        saved.set(true);
                    }
                    Err(e) => error.set(e),
                }
            });
        };
    let flush = move || {
        if let Some(t) = timer.get_value() {
            t.clear();
        }
        let Some(signature) = editing.get_untracked() else {
            return;
        };
        if !dirty.get_value() {
            return;
        }
        dirty.set_value(false);
        run(Box::pin(async move {
            api::save_signature(&signature).await?;
            store.load_preferences().await;
            Ok(())
        }));
    };
    on_cleanup(flush);
    // Change the signature being edited; it is saved shortly after the last change.
    let change = move |part: Box<dyn FnOnce(&mut Signature)>| {
        let mut current = match editing.get_untracked() {
            Some(s) => s,
            None => return,
        };
        part(&mut current);
        editing.set(Some(current));
        dirty.set_value(true);
        saved.set(false);
        if let Some(t) = timer.get_value() {
            t.clear();
        }
        timer.set_value(set_timeout_with_handle(flush, std::time::Duration::from_millis(600)).ok());
    };
    let edit = move |signature: Option<Signature>| {
        flush();
        editing.set(signature);
        editor_generation.update(|g| *g += 1);
        saved.set(false);
    };
    let set_use = move |account_id: i64, reply: bool, on: bool| {
        let Some(id) = editing.get_untracked().map(|s| s.id) else {
            return;
        };
        run(Box::pin(async move {
            let mut now = store
                .signature_defaults
                .with_untracked(|d| d.iter().find(|x| x.account_id == account_id).cloned())
                .unwrap_or(SignatureDefaults {
                    account_id,
                    new_id: None,
                    reply_id: None,
                });
            let value = on.then_some(id);
            if reply {
                now.reply_id = value;
            } else {
                now.new_id = value;
            }
            api::set_signature_defaults(&now).await?;
            store.load_preferences().await;
            Ok(())
        }));
    };
    // Switch between the editor and the signature's HTML source.
    let set_raw_html = move |raw: bool| {
        let Some(now) = editing.get_untracked() else {
            return;
        };
        if raw {
            return change(Box::new(move |s| s.raw_html = true));
        }
        // The editor holds simple formatting only; say so before anything else is dropped.
        let kept = clean_html(&now.html);
        let confirmed = shape(&kept) == shape(&now.html)
            || web_sys::window()
                .and_then(|w| w.confirm_with_message(&t("The editor keeps only simple formatting: bold, italic, lists and links. Everything else in your HTML, such as tables, colours and pictures, will be removed.")).ok())
                .unwrap_or(false);
        if confirmed {
            change(Box::new(move |s| {
                s.raw_html = false;
                s.html = kept;
            }));
            editor_generation.update(|g| *g += 1);
        }
    };
    // A new signature exists from the start, so every later change is simply saved.
    let add = move || {
        flush();
        spawn_local(async move {
            let fresh = Signature {
                id: 0,
                name: t("New signature"),
                layout: "text".into(),
                ..Default::default()
            };
            match api::save_signature(&fresh).await {
                Ok(id) => {
                    store.load_preferences().await;
                    editing.set(Some(Signature { id, ..fresh }));
                    editor_generation.update(|g| *g += 1);
                }
                Err(e) => error.set(e),
            }
        });
    };
    let remove = move || {
        let Some(signature) = editing.get_untracked() else {
            return;
        };
        if let Some(t) = timer.get_value() {
            t.clear();
        }
        dirty.set_value(false);
        spawn_local(async move {
            if let Err(e) = api::delete_signature(signature.id).await {
                return error.set(e);
            }
            store.load_preferences().await;
            editing.set(store.signatures.with_untracked(|s| s.first().cloned()));
            editor_generation.update(|g| *g += 1);
        });
    };
    // The HTML as saved: what will be sent, after scripts and the like were removed.
    let stored_html = move || {
        let id = editing.with(|e| e.as_ref().map(|s| s.id));
        store
            .signatures
            .with(|s| s.iter().find(|x| Some(x.id) == id).map(|x| x.html.clone()))
            .unwrap_or_default()
    };
    let field =
        move |get: fn(&Signature) -> bool| move || editing.with(|e| e.as_ref().is_some_and(get));
    let layouts: [(&str, &str); 4] = [
        ("text", "No picture"),
        ("left", "Left of the text"),
        ("above", "Above the text"),
        ("below", "Below the text"),
    ];

    view! {
        <div class="row gap wrap bottom-gap">
            <For each=move || store.signatures.get() key=|s| (s.id, s.name.clone()) let:s>
                {
                    let id = s.id;
                    let signature = s.clone();
                    view! { <Chip on=Signal::derive(move || editing.with(|e| e.as_ref().map(|x| x.id) == Some(id))) on_click=move || edit(Some(signature.clone()))>{s.name.clone()}</Chip> }
                }
            </For>
            <Button ghost=true class="small-btn brand" on_click=Callback::new(move |_| add())>{t("New signature")}</Button>
        </div>
        <Show when=move || editing.with(Option::is_some)>
            <label class="caption" for="sig-name">{t("Name")}</label>
            <input id="sig-name" class="box" placeholder="Work" prop:value=move || editing.with(|e| e.as_ref().map(|s| s.name.clone()).unwrap_or_default()) on:input=move |e| {
                let v = value_of(&e);
                change(Box::new(move |s| s.name = v));
            } />
            <div class="row top-gap">
                <div class="caption">{t("Signature")}</div>
                <Button ghost=true class=Signal::derive(move || if field(|s| s.raw_html)() { "small-btn push brand" } else { "small-btn push" }).get_untracked() on_click=Callback::new(move |_| set_raw_html(!field(|s| s.raw_html)()))>
                    <Icon icon=icons::CODE size=16 />
                    {move || if field(|s| s.raw_html)() { t("Back to the editor") } else { t("Edit as HTML") }}
                </Button>
            </div>
            {move || {
                let _ = editor_generation.get();
                let raw = field(|s| s.raw_html)();
                let html = editing.with_untracked(|e| e.as_ref().map(|s| s.html.clone()).unwrap_or_default());
                if raw {
                    view! {
                        <textarea class="selectable html-source" aria-label=t("Signature HTML") spellcheck="false" autocapitalize="off"
                            placeholder="<table>\n  <tr><td style=\"color:#555\">Kind regards,<br><b>Your name</b></td></tr>\n</table>"
                            prop:value=html
                            on:input=move |e| {
                                let v = value_of(&e);
                                change(Box::new(move |s| s.html = v));
                            }
                        ></textarea>
                        <p class="small faint">{t("Use inline styles, as mail programs expect. Scripts, forms and style sheets are removed when the signature is saved.")}</p>
                    }
                    .into_any()
                } else {
                    view! {
                        <div class="framed">
                            <RichText label=t("Signature") class="signature-editor" initial=html on_change=Callback::new(move |html: String| {
                                if editing.with_untracked(|e| e.as_ref().is_some_and(|s| s.html != html)) {
                                    change(Box::new(move |s| s.html = html));
                                }
                            }) />
                        </div>
                    }
                    .into_any()
                }
            }}
            <div class="caption top-gap">{t("Picture")}</div>
            <div class="row gap wrap" role="radiogroup" aria-label=t("Signature layout")>
                {layouts
                    .into_iter()
                    .map(|(layout, name)| view! {
                        <Chip on=Signal::derive(move || editing.with(|e| e.as_ref().is_some_and(|s| s.layout == layout))) on_click=move || change(Box::new(move |s| s.layout = layout.into()))>{t(name)}</Chip>
                    })
                    .collect_view()}
                <Show when=move || editing.with(|e| e.as_ref().is_some_and(|s| s.layout != "text"))>
                    <label class="chip pick">
                        {move || if field(|s| !s.image.is_empty())() { t("Change image") } else { t("Choose image") }}
                        <input type="file" accept="image/png,image/jpeg,image/gif,image/webp" class="sr-only" on:change=move |e: ev::Event| {
                            let input: web_sys::HtmlInputElement = e.target().unwrap().unchecked_into();
                            let file = input.files().and_then(|f| f.get(0));
                            input.set_value("");
                            let Some(file) = file else { return };
                            spawn_local(async move {
                                match picture_from_file(file, 320.0).await {
                                    Ok(image) => change(Box::new(move |s| s.image = image)),
                                    Err(_) => error.set(t("That file could not be read as a picture.")),
                                }
                            });
                        } />
                    </label>
                    <Show when=field(|s| !s.image.is_empty())>
                        <Button ghost=true class="small-btn" on_click=Callback::new(move |_| change(Box::new(|s| s.image.clear())))>{t("Remove image")}</Button>
                    </Show>
                </Show>
            </div>
            <Show when=move || field(|s| s.layout != "text" || s.raw_html)()>
                <div class="caption top-gap">{t("Preview")}</div>
                // Hand-written HTML is shown as saved (cleaned by the engine), so the preview is what people receive.
                <Show when=field(|s| !s.image.is_empty() || s.raw_html)>
                    {move || {
                        let preview = editing.get().map(|s| if s.raw_html { signature_html(&Signature { html: stored_html(), ..s }, None) } else { signature_html(&s, None) }).unwrap_or_default();
                        view! { <div class="rich selectable preview-box" inner_html=preview></div> }
                    }}
                </Show>
                <Show when=field(|s| s.layout != "text" && s.image.is_empty())>
                    <p class="small muted">{t("Choose a picture, such as a logo or a photo. It is made small and sent inside each message, so people see it without having to load images.")}</p>
                </Show>
            </Show>
            <div class="caption top-gap">{t("Add it automatically to")}</div>
            {move || {
                if store.accounts.with(Vec::is_empty) {
                    return view! { <p class="small faint">{t("Add an account first.")}</p> }.into_any();
                }
                let current = editing.with(|e| e.as_ref().map(|s| s.id));
                let name_of = move |id: Option<i64>| store.signatures.with(|s| s.iter().find(|x| Some(x.id) == id).map(|x| x.name.clone()));
                view! {
                    <div class="boxed-list">
                        {store.accounts.get().into_iter().map(|a| {
                            let account = a.id;
                            let now = store.signature_defaults.with(|d| d.iter().find(|x| x.account_id == account).cloned()).unwrap_or(SignatureDefaults { account_id: account, new_id: None, reply_id: None });
                            let (fresh, reply) = (now.new_id == current && current.is_some(), now.reply_id == current && current.is_some());
                            let other_new = (!fresh).then(|| name_of(now.new_id)).flatten();
                            let other_reply = (!reply).then(|| name_of(now.reply_id)).flatten();
                            let other = match (&other_new, &other_reply) {
                                (Some(a), Some(b)) if a == b => tf("New mail, replies and forwards use “{{name}}”", &[("name", a)]),
                                _ => [other_new.map(|n| tf("New mail uses “{{name}}”", &[("name", &n)])), other_reply.map(|n| tf("Replies and forwards use “{{name}}”", &[("name", &n)]))].into_iter().flatten().collect::<Vec<_>>().join(" · "),
                            };
                            view! {
                                <div class="signature-use" role="group" aria-label=a.address.clone()>
                                    <div class="grow">
                                        <div class="truncate">{a.address.clone()}</div>
                                        {(!other.is_empty()).then(|| view! { <div class="small faint">{other}</div> })}
                                    </div>
                                    <label class="check"><input type="checkbox" prop:checked=fresh on:change=move |e: ev::Event| set_use(account, false, event_target_checked(&e)) />{t("New mail")}</label>
                                    <label class="check"><input type="checkbox" prop:checked=reply on:change=move |e: ev::Event| set_use(account, true, event_target_checked(&e)) />{t("Replies and forwards")}</label>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }
                .into_any()
            }}
            <p class="small faint">{t("While writing a message you can still pick another signature, or none.")}</p>
            <div class="row top-gap">
                <span class="small faint" role="status">{move || if saved.get() { t("Saved") } else { t("Changes are saved as you make them.") }}</span>
                <Button ghost=true class="push danger" on_click=Callback::new(move |_| remove())>
                    <Icon icon=icons::TRASH size=16 />
                    {t("Delete signature")}
                </Button>
            </div>
            <Problem text=error />
        </Show>
    }
}

// ---------- the simple pages ----------

#[component]
fn Sync() -> impl IntoView {
    let store = use_store();
    view! {
        <Options label=t("Keep message text on this computer") key="body_days" default="0" options=vec![("0", t("All mail")), ("730", t("Last 2 years")), ("365", t("Last year")), ("90", t("Last 3 months"))] />
        <Note text="Sender, subject and date are always kept for all mail, so older messages stay searchable by those. Text of older messages is fetched when you open them or use \"Search the server for more\". Applies from the next sync; text already downloaded is kept." />
        <div class="caption">{t("Sync status")}</div>
        <For each=move || store.accounts.get() key=|a| a.id let:a>
            {
                let id = a.id;
                let p = move || store.progress.with(|p| p.get(&id).cloned());
                view! {
                    <div class="boxed">
                        <div class="truncate">{a.address.clone()}</div>
                        <div class=move || if p().is_some_and(|p| p.phase == "error") { "truncate small danger" } else { "truncate small muted" }>
                            {move || {
                                let text = status_text(p().as_ref());
                                if text.is_empty() { t("Waiting…") } else { text }
                            }}
                        </div>
                    </div>
                }
            }
        </For>
        <Button on_click=Callback::new(move |_| store.sync_now())>{t("Sync now")}</Button>
    }
}

#[component]
fn Mail() -> impl IntoView {
    view! {
        <Options label=t("Undo send") key="undo_seconds" default="10" options=vec![("0", t("Off")), ("5", t("5 seconds")), ("10", t("10 seconds")), ("30", t("30 seconds"))] />
        <Options label=t("Focused inbox") key="focused_inbox" default="on" on_means_not_off=true options=vec![("on", t("Split into Focused and Other")), ("off", t("One list"))] />
    }
}

#[component]
fn Appearance() -> impl IntoView {
    let store = use_store();
    let system_font = move || store.system_font.with(|f| f.0.clone());
    view! {
        <label class="caption" for="app-language">{move || t("Language")}</label>
        <select id="app-language" class="box bottom-gap" on:change=move |e| i18n::set_language(&value_of(&e))>
            <option value="en" selected=move || !i18n::is_italian()>{move || t("English")}</option>
            <option value="it" selected=i18n::is_italian>{move || t("Italian")}</option>
        </select>
        {move || {
            let _ = i18n::language();
            let font_name = system_font();
            view! {
                <Options label=t("Font") key="font" default="inter" options=vec![
                    ("inter", "Inter".to_string()),
                    ("nunito", t("Nunito (rounded)")),
                    ("system", if font_name.is_empty() { t("This computer's font") } else { tf("This computer's font ({{font}})", &[("font", &font_name)]) }),
                ] />
                <Options label=t("Text size") key="text_size" default="15" options=TEXT_SIZES.iter().map(|(v, n)| (*v, t(n))).collect() />
                <Options label=t("Time format") key="time_format" default="24" options=vec![("24", t("24-hour (15:05)")), ("12", t("AM / PM (3:05 PM)"))] />
                <Options label=t("Theme") key="theme" default="system" options=vec![("system", t("Match system")), ("light", t("Light")), ("dark", t("Dark"))] />
                <Options label=t("Message list density") key="density" default="cozy" options=vec![("roomy", t("Roomy")), ("cozy", t("Cozy")), ("compact", t("Compact"))] />
            }
        }}
    }
}

/// A list kept as a JSON setting, with a button to take an entry out.
#[component]
fn SettingList(
    key: &'static str,
    empty: &'static str,
    button: &'static str,
    #[prop(optional)] domains: bool,
) -> impl IntoView {
    let store = use_store();
    let list = Memo::new(move |_| image_senders(store.setting(key).as_deref()));
    view! {
        <Show when=move || !list.with(Vec::is_empty) fallback=move || view! { <p class="small faint bottom-gap">{t(empty)}</p> }>
            <div class="boxed-list bottom-gap">
                <For each=move || list.get() key=|e| e.clone() let:entry>
                    {
                        let shown = match entry.strip_prefix('@') {
                            Some(domain) if domains => tf("Everyone at {{domain}}", &[("domain", domain)]),
                            _ => entry.clone(),
                        };
                        view! {
                            <div class="list-entry">
                                <span class="selectable grow truncate">{shown}</span>
                                <Button class="small-btn" on_click=Callback::new(move |_| {
                                    let rest: Vec<String> = list.get_untracked().into_iter().filter(|e| *e != entry).collect();
                                    store.set_setting(key, &serde_json::to_string(&rest).unwrap_or_else(|_| "[]".into()));
                                })>{t(button)}</Button>
                            </div>
                        }
                    }
                </For>
            </div>
        </Show>
    }
}

#[component]
fn Privacy() -> impl IntoView {
    view! {
        <Options label=t("Remove trackers from mail") key="block_trackers" default="on" on_means_not_off=true options=on_off() />
        <Note text="Hidden images that report when you open a message are removed, and tracking codes are taken out of links. The message says how many were found." />
        <Options label=t("Warn about suspicious mail") key="phishing_warnings" default="on" on_means_not_off=true options=on_off() />
        <Note text="A warning appears when your mail server could not confirm the sender, when the sender's name claims to be a company the address does not belong to, when a link shows one site but leads to another, or when an address imitates ordinary letters with look-alike ones from another alphabet." />
        <Options label=t("Company logos for well-known senders") key="brand_logos" default="on" on_means_not_off=true options=on_off() />
        <Note text="These logos are part of emails, so nothing is looked up online. A logo appears only when the address belongs to that company and your mail server confirmed the sender; while emails is still learning which server that is, or if yours does no such checks, senders keep their initials." />
        <Options label=t("Download logos of senders' domains") key="sender_logos" default="off" on_means_not_off=false options=on_off() />
        <Note text="When on, emails asks favicons.page and favicon.vemetric.com for the logo of a confirmed sender's domain, such as example.com, never for an address or a message. Those services learn which domains write to you. Logos are kept for three months; personal addresses keep their initials." />
        <Options label=t("Load pictures from the internet") key="remote_images" default="off" on_means_not_off=false options=on_off() />
        <Note text="When on, pictures load as soon as a message opens and no button is shown above it. Senders can then tell that you opened their message." />
        <div class="sub-title">{t("Blocked senders")}</div>
        <p class="small muted">{t("Mail from these senders goes straight to Junk, without a notification. To block someone, right-click one of their messages and choose \"Block sender\". emails does the moving, so it happens while emails is running.")}</p>
        <SettingList key="blocked_senders" empty="Nobody is blocked." button="Unblock" domains=true />
        <div class="sub-title">{t("Senders whose images are always shown")}</div>
        <p class="small muted">{t("Pictures from the internet load without asking for these senders. Add one with \"Always from this sender\" above a message.")}</p>
        <SettingList key="image_senders" empty="No senders yet." button="Remove" />
        <p class="small muted">{t("Always on: the mail database is encrypted and passwords stay in the system's password store.")}</p>
    }
}

const ACTIONS: &[(&str, &str)] = &[
    ("move", "Move to folder"),
    ("category", "Set category"),
    ("flag", "Flag"),
    ("read", "Mark as read"),
    ("delete", "Delete"),
];

fn blank_rule() -> Rule {
    Rule {
        id: 0,
        name: String::new(),
        enabled: true,
        from_contains: String::new(),
        subject_contains: String::new(),
        action: "move".into(),
        target: "Archive".into(),
    }
}

fn describe(r: &Rule) -> String {
    let conditions = [
        (!r.from_contains.is_empty())
            .then(|| tf("from \"{{text}}\"", &[("text", &r.from_contains)])),
        (!r.subject_contains.is_empty())
            .then(|| tf("subject \"{{text}}\"", &[("text", &r.subject_contains)])),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(&format!(" {} ", t("and")));
    let action = ACTIONS
        .iter()
        .find(|(a, _)| *a == r.action)
        .map(|(_, n)| t(n))
        .unwrap_or_else(|| r.action.clone());
    let target = if matches!(r.action.as_str(), "move" | "category") {
        format!(": {}", r.target)
    } else {
        String::new()
    };
    format!("{conditions} → {action}{target}")
}

#[component]
fn Rules() -> impl IntoView {
    let rules: RwSignal<Vec<Rule>> = RwSignal::new(Vec::new());
    let editing: RwSignal<Option<Rule>> = RwSignal::new(None);
    let error = RwSignal::new(String::new());
    let reload = move || {
        spawn_local(async move {
            if let Ok(list) = api::list_rules().await {
                rules.set(list);
            }
        })
    };
    reload();
    let save = move || {
        let Some(rule) = editing.get_untracked() else {
            return;
        };
        spawn_local(async move {
            match api::save_rule(&rule).await {
                Ok(_) => {
                    editing.set(None);
                    error.set(String::new());
                    reload();
                }
                Err(e) => error.set(e),
            }
        });
    };
    let edit = move |f: Box<dyn FnOnce(&mut Rule)>| {
        editing.update(|r| {
            if let Some(r) = r {
                f(r)
            }
        })
    };
    let text_field = move |id: &'static str,
                           label: &'static str,
                           placeholder: &'static str,
                           get: fn(&Rule) -> String,
                           set: fn(&mut Rule, String)| {
        view! {
            <div>
                <label class="caption" for=id>{t(label)}</label>
                <input id=id class="box" placeholder=placeholder prop:value=move || editing.with(|r| r.as_ref().map(get).unwrap_or_default()) on:input=move |e| {
                    let v = value_of(&e);
                    edit(Box::new(move |r| set(r, v)));
                } />
            </div>
        }
    };
    let action = move || editing.with(|r| r.as_ref().map(|r| r.action.clone()).unwrap_or_default());
    view! {
        <p class="small muted bottom-gap">{t("Rules run on new mail arriving in the inbox while emails is open. The first rule that matches is applied.")}</p>
        <For each=move || rules.get() key=|r| (r.id, r.enabled, r.name.clone(), describe(r)) let:r>
            {
                let (toggle, open, delete) = (r.clone(), r.clone(), r.id);
                view! {
                    <div class="rule-row">
                        <input type="checkbox" aria-label=tf("Enable {{name}}", &[("name", &r.name)]) prop:checked=r.enabled on:change=move |e: ev::Event| {
                            let rule = Rule { enabled: event_target_checked(&e), ..toggle.clone() };
                            spawn_local(async move {
                                let _ = api::save_rule(&rule).await;
                                reload();
                            });
                        } />
                        <button type="button" class="grow plain-btn" on:click=move |_| editing.set(Some(open.clone()))>
                            <div class="truncate">{r.name.clone()}</div>
                            <div class="truncate small muted">{describe(&r)}</div>
                        </button>
                        <IconButton label=tf("Delete {{name}}", &[("name", &r.name)]) icon=icons::TRASH size=18 on_click=move |_| {
                            spawn_local(async move {
                                let _ = api::delete_rule(delete).await;
                                reload();
                            });
                        } />
                    </div>
                }
            }
        </For>
        <Show when=move || editing.with(Option::is_none)>
            <Button primary=true on_click=Callback::new(move |_| editing.set(Some(blank_rule())))>{t("New rule")}</Button>
        </Show>
        <Show when=move || editing.with(Option::is_some)>
            <div class="boxed top-gap">
                {text_field("rule-name", "Name", "Newsletters to Archive", |r| r.name.clone(), |r, v| r.name = v)}
                <div class="grid two top-gap">
                    {text_field("rule-from", "Sender contains", "newsletter@", |r| r.from_contains.clone(), |r, v| r.from_contains = v)}
                    {text_field("rule-subject", "Subject contains", "", |r| r.subject_contains.clone(), |r, v| r.subject_contains = v)}
                    <div>
                        <label class="caption" for="rule-action">{t("Then")}</label>
                        <select id="rule-action" class="box" on:change=move |e| {
                            let a = value_of(&e);
                            edit(Box::new(move |r| {
                                r.target = match a.as_str() {
                                    "category" => "Blue".into(),
                                    "move" => "Archive".into(),
                                    _ => String::new(),
                                };
                                r.action = a;
                            }));
                        }>
                            {ACTIONS.iter().map(|(v, name)| view! { <option value=*v selected=move || action() == *v>{t(name)}</option> }).collect_view()}
                        </select>
                    </div>
                    <Show when=move || action() == "move">
                        {text_field("rule-target", "Folder name", "", |r| r.target.clone(), |r, v| r.target = v)}
                    </Show>
                    <Show when=move || action() == "category">
                        <div>
                            <label class="caption" for="rule-category">{t("Category")}</label>
                            <select id="rule-category" class="box" on:change=move |e| {
                                let v = value_of(&e);
                                edit(Box::new(move |r| r.target = v));
                            }>
                                {CATEGORIES.iter().map(|(c, _)| view! { <option value=*c selected=move || editing.with(|r| r.as_ref().is_some_and(|r| r.target == *c))>{t(c)}</option> }).collect_view()}
                            </select>
                        </div>
                    </Show>
                </div>
                <div class="row gap top-gap">
                    <Button primary=true on_click=Callback::new(move |_| save())>{t("Save rule")}</Button>
                    <Button on_click=Callback::new(move |_| {
                        editing.set(None);
                        error.set(String::new());
                    })>{t("Cancel")}</Button>
                </div>
                <Problem text=error />
            </div>
        </Show>
    }
}

#[component]
fn Notifications() -> impl IntoView {
    view! {
        <Options label=t("Desktop notification when new mail arrives in Focused") key="notifications" default="on" options=on_off() />
        <p class="small muted">{t("Notifications appear only while emails is running. Whether it keeps running in the tray is set under Startup and tray.")}</p>
    }
}

#[component]
fn Startup() -> impl IntoView {
    view! {
        <Options label=t("When the window is closed") key="close_to_tray" default="on" on_means_not_off=true options=vec![("on", t("Keep running in the tray")), ("off", t("Quit emails"))] />
        <Options label=t("When you log in to this computer") key="start_at_login" default="on" on_means_not_off=true options=vec![("on", t("Start emails in the tray")), ("off", t("Do not start emails"))] />
        <p class="small muted">{t("In the tray emails keeps checking for mail; use the tray icon to open it again or to quit.")}</p>
    }
}

#[component]
fn About() -> impl IntoView {
    let store = use_store();
    let built_with: [(&str, &str); 7] = [
        ("Tauri", "https://tauri.app"),
        ("Rust", "https://www.rust-lang.org"),
        ("Leptos", "https://leptos.dev"),
        ("SQLCipher", "https://www.zetetic.net/sqlcipher/"),
        ("Tabler Icons", "https://tabler.io/icons"),
        ("Inter", "https://rsms.me/inter/"),
        ("Simple Icons", "https://simpleicons.org"),
    ];
    move || {
        let info = store.app_info.get();
        let version = info.as_ref().map(|i| i.version.clone()).unwrap_or_default();
        view! {
            <div>
                <div class="big bold">"emails"</div>
                <div class="muted">{tf("Version {{version}}", &[("version", &version)])}</div>
            </div>
            <p class="top-gap">{t("An open-source mail client. Your mail is kept on this computer, encrypted, and in sync with your mail server.")}</p>
            <div class="facts">
                <div class="fact-row">
                    <span class="fact-name">{t("Licence")}</span>
                    <span>
                        {t("Apache License, version 2.0. emails is free and open source: you may use, study, share and change it. It comes with no warranty.")} " "
                        <button type="button" class="link-btn" on:click=move |_| store.open_link("https://www.apache.org/licenses/LICENSE-2.0".into())>{t("Read the licence")}</button>
                        " · "
                        <button type="button" class="link-btn" on:click=move |_| store.open_link(crate::app::REPOSITORY.into())>{t("View the code")}</button>
                    </span>
                </div>
                {info.map(|info| view! {
                    <div class="fact-row">
                        <span class="fact-name">{t("Mail database")}</span>
                        <span class="selectable break">{format!("{}/emails.db", info.data_dir)}</span>
                    </div>
                    <div class="fact-row">
                        <span class="fact-name">{t("Encryption")}</span>
                        <span>
                            {if info.cipher.is_empty() {
                                t("Not encrypted")
                            } else {
                                tf("Encrypted with SQLCipher {{version}}. The key is in your system's password store.", &[("version", info.cipher.split(' ').next().unwrap_or_default())])
                            }}
                        </span>
                    </div>
                    <div class="fact-row">
                        <span class="fact-name">{t("Database version")}</span>
                        <span>{info.schema_version}</span>
                    </div>
                })}
                <div class="fact-row">
                    <span class="fact-name">{t("Built with")}</span>
                    <span>
                        {built_with
                            .into_iter()
                            .enumerate()
                            .map(|(i, (label, url))| view! {
                                {(i > 0).then_some(", ")}
                                <button type="button" class="link-btn" on:click=move |_| store.open_link(url.into())>{label}</button>
                            })
                            .collect_view()}
                    </span>
                </div>
            </div>
            <Button class="top-gap" on_click=Callback::new(move |_| store.set_welcome(true))>{t("Show the welcome screens again")}</Button>
        }
    }
}

#[component]
pub fn Settings() -> impl IntoView {
    let store = use_store();
    let close = move || store.open_dialog(None, None);
    let page = store.settings_page;
    view! {
        <div class="overlay" on:mousedown=move |e: ev::MouseEvent| if e.target() == e.current_target() { close() }>
            <div role="dialog" aria-modal="true" aria-label=move || t("Settings") class="dialog settings-dialog" on:keydown=move |e: ev::KeyboardEvent| if e.key() == "Escape" { close() }>
                <nav class="settings-nav" aria-label=move || t("Settings sections")>
                    <div class="settings-title">{move || t("Settings")}</div>
                    {PAGES
                        .iter()
                        .map(|(id, name, icon)| {
                            let id = *id;
                            view! {
                                <button type="button" aria-current=move || (page.get() == id).to_string() class=move || if page.get() == id { "settings-tab on" } else { "settings-tab" } on:click=move |_| page.set(id)>
                                    <Icon icon=*icon />
                                    <span>{move || t(name)}</span>
                                </button>
                            }
                        })
                        .collect_view()}
                </nav>
                <div class="settings-page">
                    <div class="row settings-head">
                        <h2 class="page-title">{move || t(PAGES.iter().find(|p| p.0 == page.get()).map(|p| p.1).unwrap_or("Settings"))}</h2>
                        <IconButton label=t("Close settings") icon=icons::X size=20 class="push" on_click=move |_| close() />
                    </div>
                    // Every page gets a scrolling area of its own, so none starts where another was left.
                    {move || {
                        let _ = i18n::language();
                        let content = match page.get() {
                            "accounts" => view! { <Accounts /> }.into_any(),
                            "signatures" => view! { <Signatures /> }.into_any(),
                            "mail" => view! { <Mail /> }.into_any(),
                            "sync" => view! { <Sync /> }.into_any(),
                            "appearance" => view! { <Appearance /> }.into_any(),
                            "privacy" => view! { <Privacy /> }.into_any(),
                            "rules" => view! { <Rules /> }.into_any(),
                            "notifications" => view! { <Notifications /> }.into_any(),
                            "startup" => view! { <Startup /> }.into_any(),
                            _ => view! { <About /> }.into_any(),
                        };
                        view! { <div class="settings-body">{content}</div> }
                    }}
                </div>
            </div>
        </div>
    }
}
