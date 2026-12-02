//! First-run welcome: what OpenWren is, add an account, pick the look, start.

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::add_account::prefer_account_kind;
use crate::api;
use crate::components::mod_name;
use crate::i18n::{t, tf};
use crate::icons::{self, Icon, IconData};
use crate::settings::TEXT_SIZES;
use crate::store::{use_store, Dialog};

const STEPS: [&str; 4] = ["Welcome", "Account", "Look", "Ready"];

#[component]
fn Point(icon: IconData, title: String, text: String) -> impl IntoView {
    view! {
        <div class="point">
            <div class="point-icon"><Icon icon=icon size=20 /></div>
            <div>
                <div>{title}</div>
                <div class="muted">{text}</div>
            </div>
        </div>
    }
}

/// A row of choices for one setting.
#[component]
fn Choice(
    label: String,
    key: &'static str,
    default: &'static str,
    options: Vec<(String, String)>,
) -> impl IntoView {
    let store = use_store();
    let value = move || store.setting(key).unwrap_or_else(|| default.to_string());
    view! {
        <div>
            <div class="muted bottom-gap-small">{label.clone()}</div>
            <div class="row gap wrap" role="radiogroup" aria-label=label>
                {options
                    .into_iter()
                    .map(|(v, name)| {
                        let (a, b, c) = (v.clone(), v.clone(), v.clone());
                        view! {
                            <button type="button" role="radio" aria-checked=move || (value() == a).to_string() class=move || if value() == b { "choice on" } else { "choice" } on:click=move |_| store.set_setting(key, &c)>
                                {name}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
        </div>
    }
}

/// A small picture of the app: three messages, one flagged as suspicious.
#[component]
fn Preview() -> impl IntoView {
    view! {
        <div class="preview" aria-hidden="true">
            <div class="preview-row">
                <div class="preview-avatar dark"><Icon icon=icons::MAIL size=17 /></div>
                <div class="grow">
                    <div class="row gap">"Mona Kane" <span class="unread-dot"></span> <span class="small brand push">"9:41"</span></div>
                    <div class="truncate muted">"Event announcement content"</div>
                </div>
            </div>
            <div class="preview-row shifted">
                <div class="preview-avatar">"PS"</div>
                <div class="grow">
                    <div>"PayPal Security"</div>
                    <div class="pill warn"><Icon icon=icons::SHIELD_CHECK size=14 />{t("Sender not confirmed")}</div>
                </div>
            </div>
            <div class="preview-row">
                <div class="preview-avatar green"><Icon icon=icons::PAPERCLIP size=17 /></div>
                <div class="grow">
                    <div>"Weekly digest"</div>
                    <div class="pill soft"><Icon icon=icons::EYE_OFF size=14 />"2 trackers removed"</div>
                </div>
            </div>
        </div>
    }
}

#[component]
pub fn Onboarding() -> impl IntoView {
    let store = use_store();
    let step = RwSignal::new(0usize);
    let had = store.accounts.with_untracked(Vec::len);
    let account_count = Memo::new(move |_| store.accounts.with(Vec::len));
    // Adding an account in the dialog moves the welcome on by itself.
    Effect::new(move |_| {
        if step.get() == 1 && account_count.get() > had {
            step.set(2);
        }
    });
    // Outlook is offered when this copy can sign in with Microsoft; asked again when a dialog
    // closes, since a client ID may have been entered in Settings meanwhile.
    let outlook = RwSignal::new(false);
    Effect::new(move |_| {
        if store.dialog.get().is_some() {
            return;
        }
        spawn_local(async move {
            if let Ok(p) = api::sign_in_providers().await {
                outlook.set(p.iter().any(|x| x == "microsoft"));
            }
        });
    });
    let add = move |kind: &'static str| {
        prefer_account_kind(kind);
        store.open_dialog(Some(Dialog::AddAccount), None);
    };
    let finish = move || {
        store.set_setting("onboarded", "yes");
        store.set_welcome(false);
    };
    let card = move |kind: &'static str, icon: IconData, title: String, text: String| {
        view! {
            <button type="button" class="welcome-card" on:click=move |_| add(kind)>
                <span class="point-icon big-icon"><Icon icon=icon size=22 /></span>
                <span>
                    <span class="block">{title}</span>
                    <span class="block muted">{text}</span>
                </span>
                <Icon icon=icons::ARROW_RIGHT class="faint push" />
            </button>
        }
    };
    view! {
        <div class="welcome" role="dialog" aria-modal="true" aria-label=t("Welcome to emails")>
            <div class="welcome-main">
                <div class="row gap">
                    <img src="logo.png" alt="" class="logo" />
                    <span class="big">"emails"</span>
                    <button type="button" class="text-btn push" on:click=move |_| finish()>{t("Skip")}</button>
                </div>
                // In a short window the page scrolls; the buttons below stay in view.
                <div class="welcome-scroll">
                    <div class="welcome-body">
                        {move || match step.get() {
                            0 => view! {
                                <h1 class="hero">{t("Mail that stays yours")}</h1>
                                <p class="lead">{t("emails is an open-source mail app for Gmail and any other mail account. It keeps your mail on this computer and tells no one what you read.")}</p>
                                <div class="points">
                                    <Point icon=icons::LOCK title=t("Private by design") text=t("Your mail is stored encrypted on this computer. No tracking, no ads.") />
                                    <Point icon=icons::SHIELD_CHECK title=t("Watches your back") text=t("Trackers are removed and suspicious messages are flagged before you click.") />
                                    <Point icon=icons::MAIL title=t("All your mail in one place") text=t("Several accounts, one inbox, and search that reaches back years.") />
                                    <div class="point">
                                        <div class="point-icon"><Icon icon=icons::CODE size=20 /></div>
                                        <div>
                                            <div>{t("Free and open source")}</div>
                                            <div class="muted">
                                                {t("No price, no ads. Every line of code is public, so you can check it yourself.")} " "
                                                <button type="button" class="link-btn" on:click=move |_| store.open_link(crate::app::REPOSITORY.into())>{t("View the code")}</button>
                                            </div>
                                        </div>
                                    </div>
                                </div>
                            }
                            .into_any(),
                            1 => view! {
                                <h1 class="title">{t("Add your mail account")}</h1>
                                <p class="muted top-gap">{t("Your password or sign-in is kept in your system's password store, never in emails's files.")}</p>
                                <Show when=move || { account_count.get() > 0 }>
                                    <p class="pill soft top-gap">
                                        <Icon icon=icons::CHECK size=16 />
                                        {move || {
                                            let n = account_count.get();
                                            let who = if n == 1 { store.accounts.with(|a| a[0].address.clone()) } else { tf("{{count}} accounts", &[("count", &n.to_string())]) };
                                            format!("{who} {}", t("added"))
                                        }}
                                    </p>
                                </Show>
                                <div class="cards">
                                    {card("google", icons::BRAND_GOOGLE, "Gmail".into(), t("With Google's sign-in or an app password"))}
                                    <Show when=move || outlook.get()>
                                        {card("microsoft", icons::BRAND_WINDOWS, "Outlook".into(), t("Outlook.com, Hotmail, Live and Microsoft 365, with Microsoft's sign-in"))}
                                    </Show>
                                    {card("apple", icons::BRAND_APPLE, "iCloud Mail".into(), t("With an app-specific password from your Apple Account"))}
                                    {card("imap", icons::MAIL, t("Other mail account"), t("Any provider, with your address and password (IMAP)"))}
                                </div>
                            }
                            .into_any(),
                            2 => view! {
                                <h1 class="title">{t("Make it yours")}</h1>
                                <p class="muted top-gap">{t("You can change all of this later in Settings.")}</p>
                                <div class="choices">
                                    <Choice label=t("Theme") key="theme" default="system" options=vec![("system".into(), t("Match my computer")), ("light".into(), t("Light")), ("dark".into(), t("Dark"))] />
                                    <Choice label=t("Text size") key="text_size" default="15" options=TEXT_SIZES.iter().map(|(v, l)| (v.to_string(), t(l))).collect() />
                                    <Choice label=t("Time") key="time_format" default="24" options=vec![("24".into(), "15:05".into()), ("12".into(), "3:05 PM".into())] />
                                </div>
                            }
                            .into_any(),
                            _ => view! {
                                <div class="ready-icon"><Icon icon=icons::CHECK size=30 /></div>
                                <h1 class="title">{t("You're all set")}</h1>
                                <p class="muted top-gap">
                                    {move || if account_count.get() > 0 { t("Your mail is downloading in the background. The newest messages appear first; older ones follow.") } else { t("Add an account any time from Settings, under Accounts.") }}
                                </p>
                                <div class="keys">
                                    {[(format!("{} K", mod_name()), t("Search all your mail")), (format!("{} N", mod_name()), t("Write a new message")), (t("Right-click"), t("Block a sender, snooze, move or view the source"))]
                                        .into_iter()
                                        .map(|(keys, what)| view! { <div class="row gap"><kbd>{keys}</kbd>{what}</div> })
                                        .collect_view()}
                                </div>
                            }
                            .into_any(),
                        }}
                    </div>
                </div>
                <div class="welcome-foot">
                    <Show when=move || { step.get() > 0 }>
                        <button type="button" class="back-btn" on:click=move |_| step.update(|s| *s -= 1)>
                            <Icon icon=icons::ARROW_LEFT />
                            {t("Back")}
                        </button>
                    </Show>
                    {move || match step.get() {
                        0 => view! { <button type="button" class="next-btn" on:click=move |_| step.set(1)>{t("Get started")} <Icon icon=icons::ARROW_RIGHT /></button> }.into_any(),
                        1 if account_count.get() > 0 => view! { <button type="button" class="next-btn" on:click=move |_| step.set(2)>{t("Continue")} <Icon icon=icons::ARROW_RIGHT /></button> }.into_any(),
                        1 => view! { <button type="button" class="back-btn" on:click=move |_| step.set(2)>{t("Do this later")}</button> }.into_any(),
                        2 => view! { <button type="button" class="next-btn" on:click=move |_| step.set(3)>{t("Continue")} <Icon icon=icons::ARROW_RIGHT /></button> }.into_any(),
                        _ => view! { <button type="button" class="next-btn" on:click=move |_| finish()>{t("Open my inbox")}</button> }.into_any(),
                    }}
                    <div class="steps push" aria-label=move || tf("Step {{current}} of {{total}}: {{name}}", &[("current", &(step.get() + 1).to_string()), ("total", "4"), ("name", &t(STEPS[step.get()]))])>
                        {(0..STEPS.len()).map(|i| view! { <span class=move || if step.get() == i { "step-dot on" } else { "step-dot" }></span> }).collect_view()}
                    </div>
                </div>
            </div>
            <div class="welcome-side">
                <Preview />
            </div>
        </div>
    }
}
