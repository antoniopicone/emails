//! Adding a Google, Outlook, Proton Mail (through Bridge) or IMAP account.

use std::cell::RefCell;

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::components::{value_of, Button, Chip, IconButton};
use crate::i18n::{t, tf};
use crate::icons;
use crate::model::{NewAccount, ServerSettings};
use crate::servers::{apple_imap_username, is_apple_address, is_google_address, is_microsoft_address, is_on_this_computer, is_proton_address};
use crate::store::{use_store, Dialog};

#[derive(Clone, PartialEq, Debug)]
pub struct Server {
    pub host: String,
    pub port: String,
    pub security: String,
    /// True once the user typed a host, so it is no longer guessed.
    pub edited: bool,
}

fn standard_port(protocol: &str, security: &str) -> u16 {
    match (protocol, security) {
        ("imap", "tls") => 993,
        ("imap", _) => 143,
        ("smtp", "tls") => 465,
        ("smtp", "starttls") => 587,
        _ => 25,
    }
}

/// The usual server name for an address, such as imap.<domain>.
pub fn guess_host(address: &str, prefix: &str) -> String {
    match address.trim().split_once('@') {
        Some((_, domain)) if !domain.is_empty() => format!("{prefix}.{}", domain.to_lowercase()),
        _ => String::new(),
    }
}

fn guessed(protocol: &str, address: &str) -> Server {
    Server {
        host: guess_host(address, protocol),
        port: standard_port(protocol, "tls").to_string(),
        security: "tls".into(),
        edited: false,
    }
}

/// Proton Mail Bridge's default servers on this computer, marked as typed.
fn bridge(protocol: &str) -> Server {
    Server {
        host: "127.0.0.1".into(),
        port: if protocol == "imap" { "1143" } else { "1025" }.into(),
        security: "none".into(),
        edited: true,
    }
}

fn valid_port(s: &Server) -> bool {
    s.port.trim().parse::<u16>().is_ok_and(|p| p >= 1)
}

fn settings(s: &Server, username: &str) -> ServerSettings {
    ServerSettings {
        host: s.host.trim().to_string(),
        port: s.port.trim().parse().unwrap_or(0),
        security: s.security.clone(),
        username: username.to_string(),
    }
}

/// What was typed, kept in memory while emails runs so closing the dialog after a failed
/// attempt loses nothing. Forgotten once the account is added. The password is not kept:
/// it lives only as long as the dialog, and is typed again after reopening it.
#[derive(Clone)]
struct Remembered {
    kind: &'static str,
    address: String,
    name: String,
    mail: (Server, Server),
    bridge: (Server, Server),
}

thread_local! {
    static REMEMBERED: RefCell<Option<Remembered>> = const { RefCell::new(None) };
    static PREFERRED: RefCell<Option<&'static str>> = const { RefCell::new(None) };
}

/// Choose which tab the dialog opens on next time (used by the welcome screen).
pub fn prefer_account_kind(kind: &'static str) {
    PREFERRED.with(|p| *p.borrow_mut() = Some(kind));
}

#[component]
fn ServerRow(
    id: &'static str,
    title: String,
    #[prop(optional)] optional: bool,
    protocol: &'static str,
    value: Signal<Server>,
    on_change: Callback<Server>,
) -> impl IntoView {
    view! {
        <label class="caption top-gap" for=id>
            {title.clone()}
            {optional.then(|| view! { <span class="faint">{format!(" ({})", t("optional, needed to send mail"))}</span> })}
        </label>
        <div class="server-row">
            <input id=id class="box" autocomplete="off" placeholder=format!("{protocol}.company.com") prop:value=move || value.get().host on:input=move |e| {
                on_change.run(Server { host: value_of(&e), edited: true, ..value.get_untracked() })
            } />
            <input class="box" inputmode="numeric" aria-label=tf("{{title}} port", &[("title", &title)]) prop:value=move || value.get().port on:input=move |e| {
                on_change.run(Server { port: value_of(&e), ..value.get_untracked() })
            } />
            <select class="box" aria-label=tf("{{title}} encryption", &[("title", &title)]) on:change=move |e| {
                let next = value_of(&e);
                let current = value.get_untracked();
                // Follow the standard port unless the user typed their own.
                let port = if current.port.trim().parse::<u16>().ok() == Some(standard_port(protocol, &current.security)) { standard_port(protocol, &next).to_string() } else { current.port.clone() };
                on_change.run(Server { security: next, port, ..current });
            }>
                <option value="tls" selected=move || value.get().security == "tls">"TLS"</option>
                <option value="starttls" selected=move || value.get().security == "starttls">"STARTTLS"</option>
                <option value="none" selected=move || value.get().security == "none">{t("None (not secure)")}</option>
            </select>
        </div>
    }
}

#[component]
pub fn AddAccount() -> impl IntoView {
    let store = use_store();
    let remembered = REMEMBERED.with(|r| r.borrow().clone());
    let start = PREFERRED
        .with(|p| p.borrow_mut().take())
        .or(remembered.as_ref().map(|r| r.kind))
        .unwrap_or("imap");
    let kind = RwSignal::new(start);
    let address = RwSignal::new(
        remembered
            .as_ref()
            .map(|r| r.address.clone())
            .unwrap_or_default(),
    );
    let name = RwSignal::new(
        remembered
            .as_ref()
            .map(|r| r.name.clone())
            .unwrap_or_default(),
    );
    let password = RwSignal::new(String::new());
    // The IMAP and Proton Mail tabs each keep their own servers.
    let mail = RwSignal::new(
        remembered
            .as_ref()
            .map(|r| r.mail.clone())
            .unwrap_or_else(|| (guessed("imap", ""), guessed("smtp", ""))),
    );
    let bridge_servers = RwSignal::new(
        remembered
            .as_ref()
            .map(|r| r.bridge.clone())
            .unwrap_or_else(|| (bridge("imap"), bridge("smtp"))),
    );
    let providers: RwSignal<Vec<String>> = RwSignal::new(Vec::new());
    spawn_local(async move {
        if let Ok(p) = api::sign_in_providers().await {
            providers.set(p);
        }
    });
    Effect::new(move |_| {
        let r = Remembered {
            kind: kind.get(),
            address: address.get(),
            name: name.get(),
            mail: mail.get(),
            bridge: bridge_servers.get(),
        };
        REMEMBERED.with(|cell| *cell.borrow_mut() = Some(r));
    });
    let busy = RwSignal::new(false);
    let error = RwSignal::new(String::new());
    // Gmail has two ways in: Google's sign-in in the browser, when this copy has a Google
    // client ID, or an app password, which works for everyone with 2-step verification.
    // `None` until the user picks one: then sign-in when it is available.
    let google_choice: RwSignal<Option<bool>> = RwSignal::new(None);
    let google_sign_in_available = move || providers.with(|p| p.iter().any(|x| x == "google"));
    let google_oauth = move || google_choice.get().unwrap_or_else(google_sign_in_available);
    let oauth = move || kind.get() == "microsoft" || (kind.get() == "google" && google_oauth());
    let guided = move || matches!(kind.get(), "google" | "microsoft" | "apple");
    let servers = move || {
        if kind.get() == "proton" {
            bridge_servers.get()
        } else {
            mail.get()
        }
    };
    let incoming = Signal::derive(move || servers().0);
    let outgoing = Signal::derive(move || servers().1);
    let set_server = move |which: usize, s: Server| {
        let target = if kind.get_untracked() == "proton" {
            bridge_servers
        } else {
            mail
        };
        target.update(|pair| if which == 0 { pair.0 = s } else { pair.1 = s });
    };
    let close = move || store.open_dialog(None, None);
    let change_kind = move |next: &'static str| {
        kind.set(next);
        error.set(String::new());
    };
    let change_address = move |value: String| {
        address.set(value.clone());
        // Only the IMAP tab's servers follow the address.
        let follow = |s: &Server, protocol: &str| {
            if s.edited {
                s.clone()
            } else {
                Server {
                    host: guess_host(&value, protocol),
                    ..s.clone()
                }
            }
        };
        mail.update(|(i, o)| {
            *i = follow(i, "imap");
            *o = follow(o, "smtp");
        });
    };

    let submit = move |e: ev::SubmitEvent| {
        e.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let user = address.get_untracked().trim().to_string();
        let (k, is_oauth, is_guided) = (kind.get_untracked(), untrack(oauth), untrack(guided));
        let (inc, out) = untrack(servers);
        let fail = |text: &str| error.set(t(text));
        if !user.contains('@') {
            return fail("Enter a full email address.");
        }
        if k == "google" && !is_oauth && password.with_untracked(|p| p.trim().is_empty()) {
            return fail("Paste the app password you created in your Google account.");
        }
        if k == "apple" && password.with_untracked(|p| p.trim().is_empty()) {
            return fail("Paste the app-specific password you created in your Apple Account.");
        }
        if !is_guided {
            if password.with_untracked(String::is_empty) {
                return fail("Enter the password for this account.");
            }
            if inc.host.trim().is_empty() {
                return fail("Enter the incoming mail server.");
            }
            if !valid_port(&inc) || (!out.host.trim().is_empty() && !valid_port(&out)) {
                return fail("Enter a port between 1 and 65535.");
            }
        }
        error.set(String::new());
        busy.set(true);
        let display = name.get_untracked().trim().to_string();
        let secret = password.get_untracked();
        spawn_local(async move {
            let result = if is_oauth {
                api::oauth_sign_in(
                    if k == "microsoft" {
                        "microsoft"
                    } else {
                        "google"
                    },
                    &user,
                    &display,
                )
                .await
                .map(|_| ())
            } else if k == "apple" {
                // iCloud Mail: TLS for reading, STARTTLS for sending (Apple's published settings).
                let server = |host: &str, port: u16, security: &str, username: String| ServerSettings {
                    host: host.into(),
                    port,
                    security: security.into(),
                    username,
                };
                let account = NewAccount {
                    address: user.clone(),
                    display_name: display.clone(),
                    password: secret.trim().to_string(),
                    imap: Some(server("imap.mail.me.com", 993, "tls", apple_imap_username(&user))),
                    smtp: Some(server("smtp.mail.me.com", 587, "starttls", user.clone())),
                };
                api::add_account(&account).await.map(|_| ())
            } else if k == "google" {
                // Google shows app passwords in groups of four; the servers want them without spaces.
                let gmail = |host: &str, port: u16| ServerSettings {
                    host: host.into(),
                    port,
                    security: "tls".into(),
                    username: user.clone(),
                };
                let account = NewAccount {
                    address: user.clone(),
                    display_name: display.clone(),
                    password: secret.split_whitespace().collect(),
                    imap: Some(gmail("imap.gmail.com", 993)),
                    smtp: Some(gmail("smtp.gmail.com", 465)),
                };
                api::add_account(&account).await.map(|_| ())
            } else {
                let account = NewAccount {
                    address: user.clone(),
                    display_name: display.clone(),
                    password: secret,
                    imap: Some(settings(&inc, &user)),
                    smtp: (!out.host.trim().is_empty()).then(|| settings(&out, &user)),
                };
                api::add_account(&account).await.map(|_| ())
            };
            match result {
                Ok(()) => {
                    REMEMBERED.with(|r| *r.borrow_mut() = None);
                    store.refresh().await;
                    store.open_dialog(None, None);
                }
                Err(e) => error.set(e),
            }
            busy.set(false);
        });
    };

    // Unencrypted is refused for anything but this computer; there, nothing crosses a network.
    let unencrypted = move || {
        if guided() {
            return Vec::new();
        }
        let (i, o) = servers();
        [Some(i), (!o.host.trim().is_empty()).then_some(o)]
            .into_iter()
            .flatten()
            .filter(|s| s.security == "none")
            .collect::<Vec<_>>()
    };
    let insecure = move || unencrypted().iter().any(|s| !is_on_this_computer(&s.host));
    let local = move || !unencrypted().is_empty() && !insecure();
    let settings_link = move || view! { <button type="button" class="link-btn" on:click=move |_| store.open_dialog(Some(Dialog::Settings), Some("accounts"))>{t("Settings")}</button> };
    let chip = move |value: &'static str, label: &'static str| view! { <Chip on=Signal::derive(move || kind.get() == value) on_click=move || change_kind(value)>{label}</Chip> };

    view! {
        <div class="overlay" on:mousedown=move |e: ev::MouseEvent| if e.target() == e.current_target() { close() }>
            <form class="dialog form-dialog" role="dialog" aria-modal="true" aria-labelledby="add-account-title" on:submit=submit on:keydown=move |e: ev::KeyboardEvent| if e.key() == "Escape" { close() }>
                <div class="row bottom-gap">
                    <h2 id="add-account-title" class="dialog-title">{t("Add account")}</h2>
                    <IconButton label=t("Close") icon=icons::X size=20 class="push" on_click=move |_| close() />
                </div>
                <div class="row gap bottom-gap" role="radiogroup" aria-label=t("Account type")>
                    {chip("google", "Google")}
                    {chip("microsoft", "Outlook")}
                    {chip("apple", "iCloud")}
                    {chip("proton", "Proton Mail")}
                    {chip("imap", "IMAP")}
                </div>

                <label class="caption" for="aa-address">{t("Email address")}</label>
                <input id="aa-address" type="email" autofocus=true autocomplete="off" class="box" placeholder="name@company.com" prop:value=move || address.get() on:input=move |e| change_address(value_of(&e)) />

                <div class=move || if guided() { "grid top-gap" } else { "grid two top-gap" }>
                    <div>
                        <label class="caption" for="aa-name">{t("Your name")} <span class="faint">{format!(" ({})", t("optional"))}</span></label>
                        <input id="aa-name" class="box" autocomplete="off" prop:value=move || name.get() on:input=move |e| name.set(value_of(&e)) />
                    </div>
                    <Show when=move || !guided()>
                        <div>
                            <label class="caption" for="aa-password">{move || if kind.get() == "proton" { t("Bridge password") } else { t("Password") }}</label>
                            <input id="aa-password" type="password" class="box" autocomplete="off" prop:value=move || password.get() on:input=move |e| password.set(value_of(&e)) />
                        </div>
                    </Show>
                </div>

                <Show when=move || kind.get() == "microsoft">
                    <p class="small muted top-gap">
                        {t("Your browser opens so you can sign in with Microsoft. emails never sees your password. For Outlook.com, Hotmail, Live and Microsoft 365 addresses.")}
                        <Show when=move || !providers.with(|p| p.iter().any(|x| x == "microsoft"))>
                            " " {t("This copy of emails needs a Microsoft client ID, entered first in")} " " {settings_link} "."
                        </Show>
                    </p>
                </Show>
                <Show when=move || kind.get() == "google" && !oauth()>
                    <div class="guide">
                        <div class="guide-title">{t("Gmail needs an app password")}</div>
                        <ol>
                            <li>{t("Turn on 2-step verification in your Google account, if it is not on yet.")}</li>
                            <li>
                                {t("Create an app password named \"emails\".")} " "
                                <button type="button" class="link-btn" on:click=move |_| store.open_link("https://myaccount.google.com/apppasswords".into())>{t("Open Google's app passwords page")}</button>
                            </li>
                            <li>{t("Paste the 16 letters below. Your normal Google password does not work here.")}</li>
                        </ol>
                    </div>
                    <label class="caption top-gap" for="aa-app-password">{t("App password")}</label>
                    <input id="aa-app-password" type="password" class="box" autocomplete="off" placeholder="abcd efgh ijkl mnop" prop:value=move || password.get() on:input=move |e| password.set(value_of(&e)) />
                    <p class="small faint top-gap">
                        {t("It is stored in your system's password store. You can remove it at any time in your Google account.")} " "
                        <button type="button" class="link-btn quiet" on:click=move |_| {
                            google_choice.set(Some(true));
                            error.set(String::new());
                        }>{t("Sign in with Google instead")}</button>
                    </p>
                </Show>
                <Show when=move || kind.get() == "google" && oauth()>
                    <p class="small muted top-gap">
                        {t("Your browser opens so you can sign in with Google. emails never sees your password.")} " "
                        {t("Google then asks you to allow emails to read, send and manage your Gmail.")}
                        <Show when=move || !google_sign_in_available()>
                            " " {t("This copy of emails needs a Google client ID, entered first in")} " " {settings_link} "."
                        </Show>
                        " "
                        <button type="button" class="link-btn" on:click=move |_| {
                            google_choice.set(Some(false));
                            error.set(String::new());
                        }>{t("Use an app password instead")}</button>
                    </p>
                </Show>
                <Show when=move || kind.get() == "imap" && is_proton_address(&address.get())>
                    <p class="small muted top-gap">
                        {t("Proton Mail is reached through Proton Mail Bridge.")} " "
                        <button type="button" class="link-btn" on:click=move |_| change_kind("proton")>{t("Set it up with Bridge")}</button>
                    </p>
                </Show>
                <Show when=move || kind.get() == "apple">
                    <div class="guide">
                        <div class="guide-title">{t("iCloud Mail needs an app-specific password")}</div>
                        <ol>
                            <li>{t("Two-factor authentication must be on for your Apple Account. It is for almost every account.")}</li>
                            <li>
                                {t("Sign in to your Apple Account, open Sign-In and Security, then App-Specific Passwords, and create one named \"emails\".")} " "
                                <button type="button" class="link-btn" on:click=move |_| store.open_link("https://account.apple.com/account/manage".into())>{t("Open your Apple Account")}</button>
                            </li>
                            <li>{t("Paste it below. Your normal Apple Account password does not work here.")}</li>
                        </ol>
                    </div>
                    <label class="caption top-gap" for="aa-apple-password">{t("App-specific password")}</label>
                    <input id="aa-apple-password" type="password" class="box" autocomplete="off" placeholder="abcd-efgh-ijkl-mnop" prop:value=move || password.get() on:input=move |e| password.set(value_of(&e)) />
                    <p class="small faint top-gap">{t("Use the address of your iCloud Mail, such as name@icloud.com, or your own domain if it is set up in iCloud+. It is stored in your system's password store; you can revoke it at any time in your Apple Account.")}</p>
                </Show>
                <Show when=move || kind.get() == "imap" && is_apple_address(&address.get())>
                    <p class="small muted top-gap">
                        {t("For iCloud Mail, use the iCloud tab: it sets up the servers for you.")} " "
                        <button type="button" class="link-btn" on:click=move |_| change_kind("apple")>{t("Switch to iCloud")}</button>
                    </p>
                </Show>
                <Show when=move || kind.get() == "imap" && is_google_address(&address.get())>
                    <p class="small muted top-gap">
                        {t("For Gmail, use the Google tab: it sets up the servers for you.")} " "
                        <button type="button" class="link-btn" on:click=move |_| change_kind("google")>{t("Switch to Google")}</button>
                    </p>
                </Show>
                <Show when=move || kind.get() == "imap" && is_microsoft_address(&address.get())>
                    <p class="small muted top-gap">
                        {t("Microsoft accepts no password here, only its own sign-in.")} " "
                        <button type="button" class="link-btn" on:click=move |_| change_kind("microsoft")>{t("Sign in with Microsoft")}</button>
                    </p>
                </Show>
                <Show when=move || kind.get() == "proton">
                    <div class="guide">
                        <div class="guide-title">{t("Proton Mail needs Proton Mail Bridge")}</div>
                        <ol>
                            <li>
                                {t("Install Bridge, start it and sign in to your Proton account.")} " "
                                <button type="button" class="link-btn" on:click=move |_| store.open_link("https://proton.me/mail/bridge".into())>{t("Get Proton Mail Bridge")}</button>
                            </li>
                            <li>{t("Copy the password Bridge shows for this address. Your Proton password does not work here.")}</li>
                            <li>{t("The servers below are Bridge's defaults. If you changed the ports in Bridge, change them here too.")}</li>
                        </ol>
                    </div>
                </Show>
                <Show when=move || !guided()>
                    <ServerRow id="aa-in" title=t("Incoming server (IMAP)") protocol="imap" value=incoming on_change=Callback::new(move |s| set_server(0, s)) />
                    <ServerRow id="aa-out" title=t("Outgoing server (SMTP)") optional=true protocol="smtp" value=outgoing on_change=Callback::new(move |s| set_server(1, s)) />
                    <Show when=insecure>
                        <p class="small danger top-gap">{t("Without encryption your password and mail travel unprotected. emails allows this only for a server on your own computer.")}</p>
                    </Show>
                    <Show when=local>
                        <p class="small faint top-gap">{t("Not encrypted, but the connection stays on this computer.")}</p>
                    </Show>
                    <p class="small faint top-gap">{t("The password is stored in your system's password store, not in emails's files.")}</p>
                </Show>

                <Show when=move || !error.with(String::is_empty)>
                    <p class="selectable form-error top-gap" role="alert">{move || error.get()}</p>
                </Show>

                <div class="dialog-buttons">
                    <Button on_click=Callback::new(move |_| close())>{t("Cancel")}</Button>
                    <Button primary=true submit=true>
                        {move || {
                            if busy.get() {
                                if oauth() { t("Waiting for the browser…") } else { t("Checking…") }
                            } else if kind.get() == "microsoft" {
                                t("Sign in with Microsoft")
                            } else if oauth() {
                                t("Sign in with Google")
                            } else {
                                t("Add account")
                            }
                        }}
                    </Button>
                </div>
            </form>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_are_guessed_from_the_address() {
        assert_eq!(guess_host("ann@Example.org", "imap"), "imap.example.org");
        assert_eq!(guess_host("ann", "imap"), "");
        assert_eq!(standard_port("smtp", "starttls"), 587);
        assert!(!valid_port(&Server {
            host: String::new(),
            port: "70000".into(),
            security: "tls".into(),
            edited: false
        }));
    }
}
