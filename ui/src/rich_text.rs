//! The rich-text editor of the composer and the signature editor.
//!
//! An editable element with a small toolbar. What it produces is rebuilt from an
//! allow-list of plain formatting (paragraphs, bold, lists, links…), so pasted web
//! pages, tracking pictures or styles never travel in a message by accident.

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlDocument, Node};

use crate::i18n::t;
use crate::icons::{self, Icon, IconData};

/// Elements kept as they are; everything else keeps only its text and children.
const KEPT: &[&str] = &[
    "p",
    "br",
    "strong",
    "em",
    "u",
    "s",
    "code",
    "pre",
    "blockquote",
    "ul",
    "ol",
    "li",
    "h1",
    "h2",
    "h3",
    "hr",
    "a",
];

fn clean_into(node: &Node, out: &mut String) {
    match node.node_type() {
        Node::TEXT_NODE => out.push_str(&crate::dom::escape(
            &node.text_content().unwrap_or_default(),
        )),
        Node::ELEMENT_NODE => {
            let Some(el) = node.dyn_ref::<Element>() else {
                return;
            };
            let tag = el.tag_name().to_ascii_lowercase();
            let tag = match tag.as_str() {
                "b" => "strong".to_string(),
                "i" => "em".to_string(),
                "strike" | "del" => "s".to_string(),
                "div" => "p".to_string(),
                "script" | "style" | "head" | "title" | "meta" | "link" | "iframe" | "object"
                | "embed" | "template" | "svg" | "math" | "img" | "video" | "audio" | "form"
                | "input" | "button" | "select" | "textarea" => return,
                other => other.to_string(),
            };
            let kept = KEPT.contains(&tag.as_str());
            if kept {
                out.push('<');
                out.push_str(&tag);
                if tag == "a" {
                    let href = el.get_attribute("href").unwrap_or_default();
                    let lower = href.trim().to_ascii_lowercase();
                    if lower.starts_with("https:")
                        || lower.starts_with("http:")
                        || lower.starts_with("mailto:")
                    {
                        out.push_str(&format!(" href=\"{}\"", crate::dom::escape(href.trim())));
                    }
                }
                out.push('>');
            }
            if !matches!(tag.as_str(), "br" | "hr") {
                let children = node.child_nodes();
                for i in 0..children.length() {
                    if let Some(child) = children.item(i) {
                        clean_into(&child, out);
                    }
                }
                if kept {
                    out.push_str(&format!("</{tag}>"));
                }
            }
        }
        _ => {}
    }
}

/// HTML as the editor keeps it: plain formatting only. Empty text gives "".
pub fn clean_html(html: &str) -> String {
    let Some(doc) = crate::dom::parse(html) else {
        return String::new();
    };
    let Some(body) = doc.body() else {
        return String::new();
    };
    let mut out = String::new();
    let children = body.child_nodes();
    for i in 0..children.length() {
        if let Some(child) = children.item(i) {
            clean_into(&child, &mut out);
        }
    }
    let text = body.text_content().unwrap_or_default();
    if text.trim().is_empty() && !out.contains("<li") && !out.contains("<hr") {
        return String::new();
    }
    out
}

fn document() -> Option<HtmlDocument> {
    crate::dom::document().dyn_into().ok()
}

fn command(name: &str, value: Option<&str>) {
    if let Some(doc) = document() {
        let _ = doc.exec_command_with_show_ui_and_value(name, false, value.unwrap_or(""));
    }
}

fn state(name: &str) -> bool {
    document()
        .and_then(|d| d.query_command_state(name).ok())
        .unwrap_or(false)
}

/// True when the selection is inside a link.
fn in_link() -> bool {
    let selection = web_sys::window().and_then(|w| w.get_selection().ok().flatten());
    let node = selection.and_then(|s| s.anchor_node());
    let element = node.and_then(|n| {
        if n.node_type() == Node::ELEMENT_NODE {
            n.dyn_into::<Element>().ok()
        } else {
            n.parent_element()
        }
    });
    element
        .and_then(|e| e.closest("a").ok().flatten())
        .is_some()
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Active {
    bold: bool,
    italic: bool,
    underline: bool,
    bullets: bool,
    numbers: bool,
    link: bool,
}

fn read_active() -> Active {
    Active {
        bold: state("bold"),
        italic: state("italic"),
        underline: state("underline"),
        bullets: state("insertUnorderedList"),
        numbers: state("insertOrderedList"),
        link: in_link(),
    }
}

#[component]
fn Tool(
    label: String,
    icon: IconData,
    active: Signal<bool>,
    on_click: Callback<()>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class=move || if active.get() { "tool on" } else { "tool" }
            aria-label=label.clone()
            title=label
            aria-pressed=move || active.get().to_string()
            // Keep the text selection: do not move focus to the button.
            on:mousedown=|e: ev::MouseEvent| e.prevent_default()
            on:click=move |_| on_click.run(())
        >
            <Icon icon=icon size=17 />
        </button>
    }
}

/// `initial` is the starting HTML; `on_change` receives the cleaned HTML as it changes.
#[component]
pub fn RichText(
    initial: String,
    #[prop(into)] on_change: Callback<String>,
    #[prop(into)] label: String,
    #[prop(optional)] autofocus: bool,
    #[prop(optional, into)] class: String,
    #[prop(optional)] toolbar_end: Option<ChildrenFn>,
) -> impl IntoView {
    let editor = NodeRef::<html::Div>::new();
    let active = RwSignal::new(Active::default());
    let start = clean_html(&initial);
    let report = move || {
        if let Some(el) = editor.get_untracked() {
            on_change.run(clean_html(&el.inner_html()));
        }
        active.set(read_active());
    };
    Effect::new(move |_| {
        if let Some(el) = editor.get() {
            // Paragraphs, not <div>s, for new lines.
            command("defaultParagraphSeparator", Some("p"));
            if autofocus {
                let _ = el.focus();
            }
        }
    });
    let selection_handle =
        window_event_listener(ev::selectionchange, move |_| active.set(read_active()));
    on_cleanup(move || selection_handle.remove());
    let run = move |name: &'static str| {
        Callback::new(move |_| {
            command(name, None);
            report();
        })
    };
    let link = Callback::new(move |_| {
        if in_link() {
            command("unlink", None);
        } else {
            let url = web_sys::window()
                .and_then(|w| {
                    w.prompt_with_message_and_default(&t("Link address"), "https://")
                        .ok()
                        .flatten()
                })
                .unwrap_or_default();
            let lower = url.trim().to_ascii_lowercase();
            if lower.starts_with("http:")
                || lower.starts_with("https:")
                || lower.starts_with("mailto:")
            {
                command("createLink", Some(url.trim()));
            }
        }
        report();
    });
    view! {
        <div class=format!("rich-text {class}")>
            // The text comes first in the page so Tab from the field above goes straight into it.
            <div
                node_ref=editor
                class="rich editor selectable"
                contenteditable="true"
                role="textbox"
                aria-multiline="true"
                aria-label=label
                inner_html=start
                on:input=move |_| report()
                on:paste=move |e: ev::ClipboardEvent| {
                    // Pasted HTML goes through the same allow-list as everything else.
                    let Some(data) = e.clipboard_data() else { return };
                    e.prevent_default();
                    let html = data.get_data("text/html").unwrap_or_default();
                    if html.trim().is_empty() {
                        command("insertText", Some(&data.get_data("text/plain").unwrap_or_default()));
                    } else {
                        command("insertHTML", Some(&clean_html(&html)));
                    }
                    report();
                }
            ></div>
            <div class="toolbar" role="toolbar" aria-label=t("Formatting")>
                <Tool label=t("Bold") icon=icons::BOLD active=Signal::derive(move || active.get().bold) on_click=run("bold") />
                <Tool label=t("Italic") icon=icons::ITALIC active=Signal::derive(move || active.get().italic) on_click=run("italic") />
                <Tool label=t("Underline") icon=icons::UNDERLINE active=Signal::derive(move || active.get().underline) on_click=run("underline") />
                <Tool label=t("Bulleted list") icon=icons::LIST active=Signal::derive(move || active.get().bullets) on_click=run("insertUnorderedList") />
                <Tool label=t("Numbered list") icon=icons::LIST_NUMBERS active=Signal::derive(move || active.get().numbers) on_click=run("insertOrderedList") />
                <Tool label=t("Link") icon=icons::LINK active=Signal::derive(move || active.get().link) on_click=link />
                {toolbar_end.map(|end| view! { <div class="toolbar-end">{end()}</div> })}
            </div>
        </div>
    }
}
