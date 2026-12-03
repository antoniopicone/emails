//! Small building blocks shared by every part of the interface.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use crate::api;
use crate::brands::{brand_for, is_light};
use crate::i18n::{t, tf};
use crate::icons::{self, Icon, IconData};
use crate::privacy::sender_confirmed;
use crate::store::{use_store, Action};

/// The colour categories, by name.
pub const CATEGORIES: &[(&str, &str)] = &[
    ("Red", "#e5484d"),
    ("Orange", "#f2994a"),
    ("Yellow", "#e2b93b"),
    ("Green", "#3fa66a"),
    ("Blue", "#378add"),
    ("Purple", "#8e6ad8"),
];

pub fn category_colour(name: &str) -> &'static str {
    CATEGORIES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
        .unwrap_or("#999")
}

#[component]
pub fn CategoryDot(name: String) -> impl IntoView {
    let label = tf("{{name}} category", &[("name", &name)]);
    view! { <span class="category-dot" title=name.clone() aria-label=label style=format!("background:{}", category_colour(&name))></span> }
}

/// Split `text` into plain and matching parts, so search matches can be highlighted.
pub fn highlight(text: &str, query: &str) -> Vec<(String, bool)> {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let lower = text.to_lowercase();
    // Lower-casing changed the length of some letter: show the text without marks.
    if words.is_empty() || lower.len() != text.len() {
        return vec![(text.to_string(), false)];
    }
    let mut hits = vec![false; text.len()];
    for word in &words {
        let mut from = 0;
        while let Some(at) = lower[from..].find(word.as_str()) {
            let start = from + at;
            hits[start..start + word.len()]
                .iter_mut()
                .for_each(|h| *h = true);
            from = start + word.len().max(1);
        }
    }
    let mut parts: Vec<(String, bool)> = Vec::new();
    for (i, c) in text.char_indices() {
        let hit = hits[i];
        match parts.last_mut() {
            Some((part, h)) if *h == hit => part.push(c),
            _ => parts.push((c.to_string(), hit)),
        }
    }
    parts
}

/// Text with search matches highlighted.
#[component]
pub fn Marked(#[prop(into)] text: String, #[prop(into)] query: String) -> impl IntoView {
    highlight(&text, &query)
        .into_iter()
        .map(|(part, hit)| {
            if hit {
                view! { <mark>{part}</mark> }.into_any()
            } else {
                part.into_any()
            }
        })
        .collect_view()
}

thread_local! {
    /// Logos already asked for in this run, by the domain of the address.
    static LOGOS: RefCell<HashMap<String, ArcRwSignal<Option<String>>>> = RefCell::default();
}

/// The downloaded logo for an address; empty until the engine has answered, and for good
/// when there is none.
fn downloaded_logo(address: &str) -> ArcRwSignal<Option<String>> {
    LOGOS.with(|logos| {
        logos
            .borrow_mut()
            .entry(crate::brands::domain_of(address))
            .or_insert_with(|| {
                let logo = ArcRwSignal::new(None);
                let (answer, address) = (logo.clone(), address.to_string());
                spawn_local(async move {
                    if let Ok(Some(url)) = api::sender_logo(&address).await {
                        answer.set(Some(url));
                    }
                });
                logo
            })
            .clone()
    })
}

/// The sender's picture: the logo of a company, or of the sender's domain, when the
/// account's mail server confirmed the sender, else initials. An address alone proves
/// nothing: anyone can write one.
/// The setting that switches downloading logos on; the engine checks it too.
const LOGO_SETTING: &str = "sender_logos";

#[component]
pub fn Avatar(
    #[prop(into)] name: String,
    #[prop(optional, into)] address: String,
    #[prop(optional)] auth: Option<String>,
    #[prop(optional)] account_id: i64,
) -> impl IntoView {
    let store = use_store();
    let initials: String = name
        .split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    move || {
        let server = store.auth_server(account_id);
        let confirmed = !address.is_empty() && sender_confirmed(auth.as_deref(), server.as_deref());
        let brand = (confirmed && store.on("brand_logos")).then(|| brand_for(&address)).flatten();
        // Only when switched on: asking tells the icon services which domains write.
        let downloaded = (confirmed && brand.is_none() && store.setting(LOGO_SETTING).as_deref() == Some("on"))
            .then(|| downloaded_logo(&address).get())
            .flatten();
        if let Some(url) = downloaded {
            // The SVG logos come on their own rounded square; the others get a white one.
            let class = if url.starts_with("data:image/svg") { "avatar avatar-image" } else { "avatar avatar-image avatar-tile" };
            return view! { <div class=class><img src=url alt="" /></div> }.into_any();
        }
        match brand {
            Some(brand) => view! {
                <div class="avatar" style=format!("background:#{}", brand.hex) title=brand.title.clone()>
                    <svg viewBox="0 0 24 24" class="avatar-logo" fill=if is_light(&brand.hex) { "#1f2328" } else { "#fff" } role="img" aria-label=format!("{} logo", brand.title)>
                        <path d=brand.path.clone()></path>
                    </svg>
                </div>
            }
            .into_any(),
            None => view! { <div class="avatar avatar-initials">{initials.clone()}</div> }.into_any(),
        }
    }
}

#[component]
pub fn Button(
    #[prop(optional)] primary: bool,
    #[prop(optional)] ghost: bool,
    #[prop(optional, into)] class: String,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] title: Option<String>,
    #[prop(optional)] submit: bool,
    #[prop(optional)] autofocus: bool,
    #[prop(optional)] on_click: Option<Callback<()>>,
    children: Children,
) -> impl IntoView {
    let variant = if primary {
        "btn-primary"
    } else if ghost {
        "btn-ghost"
    } else {
        "btn-default"
    };
    view! {
        <button
            type=if submit { "submit" } else { "button" }
            class=format!("btn {variant} {class}")
            disabled=move || disabled.get()
            title=title
            autofocus=autofocus
            on:click=move |_| {
                if let Some(f) = on_click {
                    f.run(())
                }
            }
        >
            {children()}
        </button>
    }
}

/// Square icon-only button; `label` is the accessible name and tooltip.
#[component]
pub fn IconButton(
    #[prop(into)] label: Signal<String>,
    icon: IconData,
    #[prop(default = 19)] size: u32,
    #[prop(optional, into)] active: Signal<bool>,
    #[prop(optional, into)] class: String,
    #[prop(into)] on_click: Callback<ev::MouseEvent>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            aria-label=move || label.get()
            title=move || label.get()
            aria-pressed=move || active.get().to_string()
            class=move || format!("icon-btn {} {class}", if active.get() { "active" } else { "" })
            on:click=move |e| on_click.run(e)
        >
            <Icon icon=icon size=size />
        </button>
    }
}

#[component]
pub fn Chip(
    #[prop(into)] on: Signal<bool>,
    #[prop(into)] on_click: Callback<()>,
    children: Children,
) -> impl IntoView {
    view! {
        <button type="button" aria-pressed=move || on.get().to_string() class=move || if on.get() { "chip on" } else { "chip" } on:click=move |_| on_click.run(())>
            {children()}
        </button>
    }
}

#[component]
pub fn Divider() -> impl IntoView {
    view! { <span class="divider"></span> }
}

/// One entry of a menu.
#[derive(Clone)]
pub enum MenuItem {
    Action {
        label: String,
        icon: Option<IconData>,
        run: Action,
        danger: bool,
        checked: bool,
    },
    /// A group that opens in place ("Move to").
    Sub {
        label: String,
        icon: Option<IconData>,
        items: Vec<(String, Action)>,
    },
    /// The colour categories of a message as a row of dots.
    Categories {
        id: i64,
        categories: Vec<String>,
    },
    Divider,
}

impl MenuItem {
    pub fn action(
        label: impl Into<String>,
        icon: Option<IconData>,
        run: impl Fn() + Send + Sync + 'static,
    ) -> MenuItem {
        MenuItem::Action {
            label: label.into(),
            icon,
            run: Arc::new(run),
            danger: false,
            checked: false,
        }
    }
    pub fn danger(
        label: impl Into<String>,
        icon: Option<IconData>,
        run: impl Fn() + Send + Sync + 'static,
    ) -> MenuItem {
        MenuItem::Action {
            label: label.into(),
            icon,
            run: Arc::new(run),
            danger: true,
            checked: false,
        }
    }
    pub fn label(&self) -> Option<&str> {
        match self {
            MenuItem::Action { label, .. } | MenuItem::Sub { label, .. } => Some(label),
            _ => None,
        }
    }
}

/// A menu entry that opens a short list right under itself.
#[component]
fn SubMenu(
    label: String,
    icon: Option<IconData>,
    items: Vec<(String, Action)>,
    close: Callback<()>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        <button type="button" role="menuitem" aria-expanded=move || open.get().to_string() class="menu-row" on:click=move |_| open.update(|o| *o = !*o)>
            <span class="menu-icon">{icon.map(|i| view! { <Icon icon=i size=16 /> })}</span>
            {label}
            <span class="menu-arrow">{move || if open.get() { "▾" } else { "▸" }}</span>
        </button>
        <Show when=move || open.get()>
            <div class="submenu">
                {items
                    .clone()
                    .into_iter()
                    .map(|(label, run)| {
                        view! {
                            <button type="button" role="menuitem" class="submenu-row" on:click=move |_| {
                                close.run(());
                                run();
                            }>
                                {label}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
        </Show>
    }
}

#[component]
fn CategoryRow(id: i64, categories: Vec<String>, close: Callback<()>) -> impl IntoView {
    let store = use_store();
    view! {
        <div class="category-row" role="group" aria-label=t("Colour categories")>
            <span class="menu-icon"><Icon icon=icons::TAG size=16 /></span>
            {CATEGORIES
                .iter()
                .map(|(name, colour)| {
                    let on = categories.iter().any(|c| c == name);
                    let current = categories.clone();
                    view! {
                        <button
                            type="button"
                            title=if on { tf("Remove {{name}}", &[("name", name)]) } else { name.to_string() }
                            aria-label=tf("{{name}} category", &[("name", name)])
                            aria-pressed=on.to_string()
                            class=if on { "category-choice on" } else { "category-choice" }
                            style=format!("background:{colour}")
                            on:click=move |_| {
                                close.run(());
                                let next: Vec<String> = if on { current.iter().filter(|c| c != name).cloned().collect() } else { current.iter().cloned().chain([name.to_string()]).collect() };
                                store.set_categories(id, next);
                            }
                        ></button>
                    }
                })
                .collect_view()}
        </div>
    }
}

#[component]
fn MenuList(items: Vec<MenuItem>, close: Callback<()>) -> impl IntoView {
    items
        .into_iter()
        .map(|item| match item {
            MenuItem::Divider => view! { <div class="menu-divider"></div> }.into_any(),
            MenuItem::Categories { id, categories } => view! { <CategoryRow id=id categories=categories close=close /> }.into_any(),
            MenuItem::Sub { label, icon, items } => view! { <SubMenu label=label icon=icon items=items close=close /> }.into_any(),
            MenuItem::Action { label, icon, run, danger, checked } => view! {
                <button type="button" role="menuitem" class=if danger { "menu-row danger" } else { "menu-row" } on:click=move |_| {
                    close.run(());
                    run();
                }>
                    <span class="menu-icon">{if checked { Some("✓".into_any()) } else { icon.map(|i| view! { <Icon icon=i size=16 /> }.into_any()) }}</span>
                    {label}
                </button>
            }
            .into_any(),
        })
        .collect_view()
}

/// Where a popup sits on screen, as CSS.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub from_right: bool,
}

impl Place {
    fn style(&self, rows: usize) -> String {
        let window = web_sys::window();
        let width = window
            .as_ref()
            .and_then(|w| w.inner_width().ok())
            .and_then(|v| v.as_f64())
            .unwrap_or(1200.0);
        let height = window
            .as_ref()
            .and_then(|w| w.inner_height().ok())
            .and_then(|v| v.as_f64())
            .unwrap_or(800.0);
        // Keep the menu on screen near the bottom and right edges.
        let top = self.y.min(height - rows as f64 * 32.0 - 16.0).max(4.0);
        if self.from_right {
            format!("right:{}px;top:{top}px", (width - self.x).max(4.0))
        } else {
            format!("left:{}px;top:{top}px", self.x.min(width - 230.0).max(4.0))
        }
    }
}

/// A menu at a point on screen. Clicking anywhere else or pressing Escape closes it.
#[component]
pub fn PopupMenu(
    place: Place,
    items: Vec<MenuItem>,
    #[prop(into)] on_close: Callback<()>,
) -> impl IntoView {
    let style = place.style(items.len());
    let handle = window_event_listener(ev::keydown, move |e| {
        if e.key() == "Escape" {
            on_close.run(());
        }
    });
    on_cleanup(move || handle.remove());
    view! {
        <div class="popup-layer" on:mousedown=move |_| on_close.run(()) on:contextmenu=move |e| {
            e.prevent_default();
            on_close.run(());
        }>
            <div role="menu" class="popup menu" style=style on:mousedown=|e| e.stop_propagation()>
                <MenuList items=items close=on_close />
            </div>
        </div>
    }
}

/// A button that opens a small menu below it. `items` is built when the menu opens.
#[component]
pub fn Menu(
    #[prop(into)] label: Signal<String>,
    icon: IconData,
    #[prop(default = 19)] size: u32,
    #[prop(optional)] align_right: bool,
    items: Callback<(), Vec<MenuItem>>,
) -> impl IntoView {
    let open: RwSignal<Option<Place>> = RwSignal::new(None);
    let toggle = move |e: ev::MouseEvent| {
        if open.get_untracked().is_some() {
            return open.set(None);
        }
        let Some(target) = e
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let r = target.get_bounding_client_rect();
        open.set(Some(Place {
            x: if align_right { r.right() } else { r.left() },
            y: r.bottom() + 4.0,
            from_right: align_right,
        }));
    };
    view! {
        <button
            type="button"
            class="icon-btn menu-button"
            aria-label=move || label.get()
            title=move || label.get()
            aria-haspopup="menu"
            aria-expanded=move || open.get().is_some().to_string()
            on:click=toggle
        >
            <Icon icon=icon size=size />
        </button>
        {move || open.get().map(|place| view! { <PopupMenu place=place items=items.run(()) on_close=move || open.set(None) /> })}
    }
}

/// The value of an input or textarea event.
pub fn value_of(e: &ev::Event) -> String {
    event_target_value(e)
}

/// True while the user is typing somewhere, so single-key shortcuts must not fire.
pub fn typing(target: Option<web_sys::EventTarget>) -> bool {
    let Some(el) = target.and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else {
        return false;
    };
    el.is_content_editable() || matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
}

/// True when the shortcut key of this system is held: Cmd on macOS, Ctrl elsewhere.
pub fn is_mac() -> bool {
    web_sys::window()
        .and_then(|w| w.navigator().user_agent().ok())
        .is_some_and(|ua| ua.contains("Mac"))
}

pub fn modifier(e: &web_sys::KeyboardEvent) -> bool {
    if is_mac() {
        e.meta_key()
    } else {
        e.ctrl_key()
    }
}

/// How the shortcut key is written in hints.
pub fn mod_name() -> &'static str {
    if is_mac() {
        "⌘"
    } else {
        "Ctrl"
    }
}

/// "212 KB"
pub fn file_size(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round())
    } else {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_are_marked() {
        assert_eq!(
            highlight("Invoice for March", "march inv"),
            vec![
                ("Inv".into(), true),
                ("oice for ".into(), false),
                ("March".into(), true)
            ]
        );
        assert_eq!(highlight("abc", ""), vec![("abc".into(), false)]);
        assert_eq!(file_size(2048), "2 KB");
    }
}
