//! Signatures as they go into a message.

use crate::model::Signature;

/// The content id a signature's picture has inside a sent message.
pub const SIGNATURE_CID: &str = "signature-image";

pub fn has_picture(s: &Signature) -> bool {
    !s.image.is_empty() && s.layout != "text"
}

/// A signature as HTML. With a picture it is laid out with a table, the one layout every
/// mail program shows the same way. `src` is the stored image for previews, `cid:` when sent.
pub fn signature_html(s: &Signature, src: Option<&str>) -> String {
    if !has_picture(s) {
        return s.html.clone();
    }
    let src = crate::dom::escape(src.unwrap_or(&s.image));
    let picture = |width: u32| {
        format!("<img src=\"{src}\" width=\"{width}\" alt=\"\" style=\"display:block;border:0\">")
    };
    match s.layout.as_str() {
        "below" => format!("{}<div style=\"margin-top:8px\">{}</div>", s.html, picture(160)),
        "above" => format!("<div style=\"margin-bottom:8px\">{}</div>{}", picture(160), s.html),
        _ => format!(
            "<table cellpadding=\"0\" cellspacing=\"0\" border=\"0\"><tr><td style=\"padding-right:14px;vertical-align:top\">{}</td><td style=\"vertical-align:top\">{}</td></tr></table>",
            picture(96),
            s.html
        ),
    }
}
