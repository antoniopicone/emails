//! Small helpers over the browser's own HTML parser. Parsing with `DOMParser` never runs
//! scripts or loads anything: the document it returns is inert.

use wasm_bindgen::JsCast;
use web_sys::{Document, DomParser, Element, SupportedType};

/// Parse HTML into an inert document.
pub fn parse(html: &str) -> Option<Document> {
    DomParser::new()
        .ok()?
        .parse_from_string(html, SupportedType::TextHtml)
        .ok()
}

/// Every element matching `selector`, as a list that stays valid while elements are removed.
pub fn all(doc: &Document, selector: &str) -> Vec<Element> {
    let Ok(list) = doc.query_selector_all(selector) else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|i| list.item(i)?.dyn_into::<Element>().ok())
        .collect()
}

/// The body of a parsed document as HTML.
pub fn body_html(doc: &Document) -> String {
    doc.body().map(|b| b.inner_html()).unwrap_or_default()
}

/// The text of some HTML, as a reader would see it.
pub fn text_of(html: &str) -> String {
    parse(html)
        .and_then(|d| d.body())
        .and_then(|b| b.text_content())
        .unwrap_or_default()
}

/// Escape text for HTML.
pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Plain text as paragraphs of HTML: blank lines separate paragraphs, single newlines become breaks.
pub fn paragraphs(text: &str) -> String {
    let mut out = String::new();
    let normalized = text.replace("\r\n", "\n");
    let mut block = String::new();
    let flush = |block: &mut String, out: &mut String| {
        let trimmed = block.trim();
        if !trimmed.is_empty() {
            out.push_str(&format!("<p>{}</p>", escape(trimmed).replace('\n', "<br>")));
        }
        block.clear();
    };
    for line in normalized.split('\n') {
        if line.trim().is_empty() {
            flush(&mut block, &mut out);
        } else {
            if !block.is_empty() {
                block.push('\n');
            }
            block.push_str(line);
        }
    }
    flush(&mut block, &mut out);
    out
}

pub fn document() -> Document {
    web_sys::window()
        .and_then(|w| w.document())
        .expect("a document")
}

/// The element with this id.
pub fn by_id(id: &str) -> Option<web_sys::HtmlElement> {
    document().get_element_by_id(id)?.dyn_into().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_becomes_paragraphs() {
        assert_eq!(
            super::paragraphs("Hi <you>\nthere\n\n\nBye"),
            "<p>Hi &lt;you&gt;<br>there</p><p>Bye</p>"
        );
        assert_eq!(super::paragraphs("  \n "), "");
    }
}
