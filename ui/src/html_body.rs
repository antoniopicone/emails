//! Mail HTML in a locked-down frame.
//!
//! The HTML is already sanitised by the engine (ammonia). On top of that the frame runs
//! no scripts (sandbox without `allow-scripts`), and its own policy blocks every network
//! request; remote images load only after the reader asks, and only over HTTPS. The
//! app's policy (tauri.conf.json) allows `img-src https:` for that; the frame's stricter
//! policy is what keeps them blocked by default.

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::Button;
use crate::i18n::{t, tf};
use crate::store::use_store;

/// Senders whose pictures are always shown, as kept in the "image_senders" setting.
pub fn image_senders(setting: Option<&str>) -> Vec<String> {
    serde_json::from_str::<Vec<serde_json::Value>>(setting.unwrap_or("[]"))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

/// Only web and mail links may leave the frame.
fn allowed_link(href: &str) -> bool {
    let lower = href.trim_start().to_ascii_lowercase();
    lower.starts_with("http:") || lower.starts_with("https:") || lower.starts_with("mailto:")
}

/// The frame runs no scripts, and in WebKit that also silences click handlers added from
/// outside. So every link points at a blank page of the app itself, with the real address
/// after the #; the frame's load event sees it arrive there and opens the address.
fn framed(html: &str) -> String {
    let Some(doc) = crate::dom::parse(html) else {
        return String::new();
    };
    let base = web_sys::window()
        .and_then(|w| w.location().href().ok())
        .unwrap_or_default();
    let stop = web_sys::Url::new_with_base("link.html", &base)
        .map(|u| u.href())
        .unwrap_or_else(|_| "link.html".into());
    for link in crate::dom::all(&doc, "a[href]") {
        let href = link.get_attribute("href").unwrap_or_default();
        let _ = link.remove_attribute("target");
        if !allowed_link(&href) {
            let _ = link.remove_attribute("href");
            continue;
        }
        let _ = link.set_attribute("data-href", &href);
        if link.get_attribute("title").is_none() {
            let _ = link.set_attribute("title", &href);
        }
        let _ = link.set_attribute(
            "href",
            &format!(
                "{stop}#{}",
                String::from(js_sys::encode_uri_component(&href))
            ),
        );
    }
    crate::dom::body_html(&doc)
}

/// True when the HTML has a picture to download from the internet.
fn has_remote_images(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.match_indices("<img").any(|(at, _)| {
        let tag = &lower[at..lower[at..].find('>').map_or(lower.len(), |e| at + e)];
        tag.contains("src=\"https:") || tag.contains("src='https:") || tag.contains("src=https:")
    })
}

fn absolute(path: &str) -> String {
    let base = web_sys::window()
        .and_then(|w| w.location().href().ok())
        .unwrap_or_default();
    web_sys::Url::new_with_base(path, &base)
        .map(|u| u.href())
        .unwrap_or_else(|_| path.to_string())
}

/// `confirmed` says the account's mail server confirmed `sender`; only then does
/// "always show images" apply, because a From address is easy to forge.
#[component]
pub fn HtmlBody(
    html: String,
    sender: String,
    confirmed: bool,
) -> impl IntoView {
    let store = use_store();
    let frame = NodeRef::<html::Iframe>::new();
    let address = sender.trim().to_lowercase();
    let trusted = Memo::new(move |_| image_senders(store.setting("image_senders").as_deref()));
    let addr = address.clone();
    let always =
        Memo::new(move |_| confirmed && !addr.is_empty() && trusted.with(|t| t.contains(&addr)));
    let once = RwSignal::new(false);
    // Settings, Privacy: load pictures from the internet without asking.
    let load_all = Memo::new(move |_| store.setting("remote_images").as_deref() == Some("on"));
    let images = move || load_all.get() || once.get() || always.get();
    let addr = address.clone();
    let set_always = move |on: bool| {
        let mut list = trusted.get_untracked();
        list.retain(|a| *a != addr);
        if on {
            list.push(addr.clone());
        }
        store.set_setting(
            "image_senders",
            &serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()),
        );
    };
    let set_always_off = set_always.clone();
    let remote = has_remote_images(&html);
    let body = framed(&html);
    // Bumped to draw the frame afresh after a link took it away.
    let shown = RwSignal::new(0u32);
    let height = RwSignal::new(120);

    let doc = Memo::new(move |_| {
        let img = if images() {
            "data: cid: https:"
        } else {
            "data: cid:"
        };
        let font = store.setting("font").unwrap_or_default();
        let font_url = absolute(if font == "nunito" {
            "fonts/nunito.woff2"
        } else {
            "fonts/inter.woff2"
        });
        let origin = web_sys::Url::new(&font_url)
            .map(|u| u.origin())
            .unwrap_or_default();
        let (system, light) = store.system_font.get();
        let family = if font == "system" {
            crate::app::font_stack("system", &system)
        } else {
            "\"Emails Sans\", system-ui, sans-serif".to_string()
        };
        let weight = if font == "system" && light { 300 } else { 400 };
        let size = store.setting("text_size").unwrap_or_else(|| "15".into());
        let size: u32 = size.parse().unwrap_or(15).clamp(10, 30);
        // Mail is always shown dark on white: in the dark theme it becomes a white sheet.
        let padding = if crate::app::dark_theme(store.setting("theme").as_deref()) {
            "12px 14px"
        } else {
            "2px 0"
        };
        format!(
            r#"<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src {img}; style-src 'unsafe-inline'; font-src {origin}; form-action 'none'; base-uri 'none'">
<style>
  @font-face {{ font-family: "Emails Sans"; src: url("{font_url}") format("woff2"); font-weight: 200 1000; }}
  html, body {{ margin: 0; padding: 0; }}
  body {{ font: {weight} {size}px/1.6 {family}; color: #1f2328; background: #fff; padding: {padding}; overflow-wrap: anywhere; }}
  img {{ max-width: 100%; height: auto; }}
  a {{ color: #1a64b0; }}
  blockquote {{ margin: 0 0 0 8px; padding-left: 10px; border-left: 3px solid #e3e6ea; color: #5f6772; }}
</style></head><body>{body}</body></html>"#
        )
    });

    let on_load = move |_| {
        let Some(iframe) = frame.get() else { return };
        // A clicked link takes the frame to link.html#<address>: open it and show the message again.
        if let Some(location) = iframe.content_window().map(|w| w.location()) {
            match location.pathname() {
                Ok(path) if path.ends_with("/link.html") => {
                    let hash = location.hash().unwrap_or_default();
                    let target = js_sys::decode_uri_component(hash.trim_start_matches('#'))
                        .map(String::from)
                        .unwrap_or_default();
                    if allowed_link(&target) {
                        store.open_link(target);
                    }
                    shown.update(|n| *n += 1);
                    return;
                }
                Err(_) => {
                    shown.update(|n| *n += 1); // the frame went somewhere unreadable: bring the message back
                    return;
                }
                _ => {}
            }
        }
        crate::kinetic::forward_wheel(&iframe);
        let Some(inner) = iframe.content_document() else {
            return;
        };
        let measure_doc = inner.clone();
        let measure = move || {
            if let Some(root) = measure_doc.document_element() {
                height.set(root.scroll_height());
            }
        };
        measure();
        // Handed to JavaScript, the handlers are freed with the frame's document.
        let on_image = Closure::<dyn FnMut()>::new(measure.clone()).into_js_value();
        for img in crate::dom::all(&inner, "img") {
            let _ = img.add_event_listener_with_callback("load", on_image.unchecked_ref());
        }
        // Links never navigate the frame; they open in the system browser.
        let on_click =
            Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |e: web_sys::MouseEvent| {
                let Some(link) = e
                    .target()
                    .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                    .and_then(|el| el.closest("a[href]").ok().flatten())
                else {
                    return;
                };
                e.prevent_default();
                let target = link
                    .get_attribute("data-href")
                    .or_else(|| link.get_attribute("href"))
                    .unwrap_or_default();
                if allowed_link(&target) {
                    store.open_link(target);
                }
            })
            .into_js_value();
        let _ = inner.add_event_listener_with_callback("click", on_click.unchecked_ref());
    };

    let addr = address.clone();
    view! {
        <div>
            <Show when=move || remote && !images()>
                <div class="notice">
                    <span class="notice-text">{t("Images from the internet are hidden to protect your privacy.")}</span>
                    <span class="notice-actions">
                        <Button class="small-btn" on_click=Callback::new(move |_| once.set(true))>{t("Show images")}</Button>
                        {
                            let set_always = set_always.clone();
                            (!addr.is_empty() && confirmed).then(|| view! { <Button class="small-btn" on_click=Callback::new(move |_| set_always(true))>{t("Always from this sender")}</Button> })
                        }
                    </span>
                </div>
            </Show>
            <Show when=move || remote && always.get() && !load_all.get()>
                {
                    let set_always_off = set_always_off.clone();
                    view! {
                        <p class="small faint pad-x">
                            {tf("Images from {{address}} are always shown.", &[("address", &address)])} " "
                            <button type="button" class="link-btn" on:click=move |_| set_always_off(false)>{t("Stop")}</button>
                        </p>
                    }
                }
            </Show>
            {move || {
                let _ = shown.get();
                view! {
                    <iframe
                        node_ref=frame
                        title=t("Message")
                        sandbox="allow-same-origin"
                        srcdoc=move || doc.get()
                        on:load=on_load
                        style=move || format!("height:{}px", height.get())
                        class="mail-frame"
                    ></iframe>
                }
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_links_leave_the_frame() {
        assert!(
            allowed_link("https://example.com")
                && allowed_link("mailto:a@b.c")
                && allowed_link(" HTTP://x")
        );
        assert!(
            !allowed_link("javascript:alert(1)")
                && !allowed_link("file:///etc/passwd")
                && !allowed_link("data:text/html,x")
        );
    }

    #[test]
    fn remote_pictures_are_noticed() {
        assert!(has_remote_images(
            r#"<p><img alt="" src="https://t.example/x.png"></p>"#
        ));
        assert!(!has_remote_images(r#"<img src="cid:logo">"#));
        assert_eq!(image_senders(Some(r#"["a@b.c", 3]"#)), vec!["a@b.c"]);
    }
}
