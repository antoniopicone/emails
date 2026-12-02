//! Tabler icons (MIT), drawn inline. The drawings are generated into `icons_gen.rs`.

use leptos::prelude::*;

pub use crate::icons_gen::*;

pub type IconData = (&'static str, bool);

#[component]
pub fn Icon(
    icon: IconData,
    #[prop(default = 18)] size: u32,
    #[prop(default = 1.6)] stroke: f64,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let (drawing, filled) = icon;
    view! {
        <svg
            xmlns="http://www.w3.org/2000/svg"
            width=size
            height=size
            viewBox="0 0 24 24"
            fill=if filled { "currentColor" } else { "none" }
            stroke=if filled { "none" } else { "currentColor" }
            stroke-width=stroke
            stroke-linecap="round"
            stroke-linejoin="round"
            class=format!("icon {class}")
            aria-hidden="true"
            inner_html=drawing
        ></svg>
    }
}
