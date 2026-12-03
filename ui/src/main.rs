//! The emails interface, written in Rust and compiled to WebAssembly.
//! It runs in Tauri's web view and talks to the mail engine through `tauri.rs`.

mod actions;
mod add_account;
mod api;
mod app;
mod brands;
mod components;
mod composer;
mod dates;
mod dom;
mod folder_pane;
mod html_body;
mod i18n;
mod icons;
#[allow(dead_code)]
mod icons_gen;
mod kinetic;
mod mailto;
mod message_list;
mod model;
mod onboarding;
mod privacy;
mod reading_pane;
mod rich_text;
mod servers;
mod settings;
mod signature;
mod store;
mod tauri;
mod whats_new;

use leptos::prelude::*;

/// A typed value as JSON, for the arguments of a command.
pub fn tauri_value<T: serde::Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or_default()
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(|| {
        i18n::init();
        let store = store::Store::new();
        provide_context(store);
        store.init();
        view! { <app::App /> }
    });
}
