//! What can be done to a message, shared by the right-click menu and the reading pane.

use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::components::MenuItem;
use crate::i18n::{t, tf};
use crate::icons;
use crate::model::{MessageSummary, MoveTarget};
use crate::store::Store;

/// Mail services where each address is a different person: blocking the whole domain makes no sense.
fn personal(address: &str) -> bool {
    const SERVICES: &[&str] = &[
        "gmail",
        "googlemail",
        "outlook",
        "hotmail",
        "live",
        "msn",
        "yahoo",
        "ymail",
        "icloud",
        "me",
        "mac",
        "aol",
        "proton",
        "protonmail",
        "pm",
        "gmx",
        "web",
        "mail",
        "zoho",
        "fastmail",
        "orange",
        "free",
        "laposte",
        "wanadoo",
        "sfr",
        "bluewin",
    ];
    let domain = crate::brands::domain_of(address);
    domain.split_once('.').is_some_and(|(name, rest)| {
        SERVICES.contains(&name)
            && !rest.is_empty()
            && rest.chars().all(|c| c.is_ascii_lowercase() || c == '.')
    })
}

/// Unix seconds for the snooze choices: in 3 hours, tomorrow at 8:00, Monday at 8:00.
pub fn snooze_times() -> Vec<(String, i64)> {
    let now = js_sys::Date::new_0();
    let later = (now.get_time() / 1000.0) as i64 + 3 * 3600;
    let tomorrow = js_sys::Date::new_with_year_month_day_hr_min_sec(
        now.get_full_year(),
        now.get_month() as i32,
        now.get_date() as i32 + 1,
        8,
        0,
        0,
    );
    let mut monday = js_sys::Date::new(&tomorrow.clone().into());
    while monday.get_day() != 1 {
        monday = js_sys::Date::new_with_year_month_day_hr_min_sec(
            monday.get_full_year(),
            monday.get_month() as i32,
            monday.get_date() as i32 + 1,
            8,
            0,
            0,
        );
    }
    let at = |d: &js_sys::Date| (d.get_time() / 1000.0) as i64;
    vec![
        (t("In 3 hours"), later),
        (t("Tomorrow at 8:00"), at(&tomorrow)),
        (t("Monday at 8:00"), at(&monday)),
    ]
}

/// The folder name as shown: standard folders in the reader's language.
pub fn folder_label(role: &str, name: &str) -> String {
    match role {
        "inbox" => t("Inbox"),
        "drafts" => t("Drafts"),
        "sent" => t("Sent"),
        "trash" => t("Trash"),
        "junk" => t("Junk"),
        "archive" => t("Archive"),
        _ => name.to_string(),
    }
}

fn ids_for(store: Store, m: &MessageSummary) -> Vec<i64> {
    let targets = store.targets();
    if targets.contains(&m.id) {
        targets
    } else {
        vec![m.id]
    }
}

/// Folders of the message's account that it can move to.
pub fn move_items(store: Store, m: &MessageSummary) -> Vec<(String, crate::store::Action)> {
    let ids = ids_for(store, m);
    store.folders.with_untracked(|folders| {
        folders
            .iter()
            .filter(|f| f.account_id == m.account_id && f.id != m.folder_id && f.role != "drafts")
            .map(|f| {
                let (ids, folder) = (ids.clone(), f.id);
                let run: crate::store::Action =
                    Arc::new(move || store.move_messages(ids.clone(), MoveTarget::Folder(folder)));
                (folder_label(&f.role, &f.name), run)
            })
            .collect()
    })
}

pub fn snooze_items(store: Store, id: i64) -> Vec<MenuItem> {
    snooze_times()
        .into_iter()
        .map(|(label, at)| MenuItem::action(label, None, move || store.snooze(id, Some(at))))
        .collect()
}

/// Save the whole message as an .eml file where the user chooses.
pub fn save_message(store: Store, m: &MessageSummary) {
    let name = format!(
        "{}.eml",
        (if m.subject.is_empty() {
            "message"
        } else {
            &m.subject
        })
        .chars()
        .map(|c| if c.is_alphanumeric() || " .-_".contains(c) {
            c
        } else {
            '_'
        })
        .take(60)
        .collect::<String>()
    );
    let id = m.id;
    spawn_local(async move {
        match api::save_message(id, &name).await {
            Ok(true) => store.show_toast(t("Message saved"), None, None),
            Ok(false) => {}
            Err(e) => store.show_toast(e, None, None),
        }
    });
}

/// The right-click menu of a message, also used for "More actions".
pub fn message_menu(store: Store, m: &MessageSummary) -> Vec<MenuItem> {
    let ids = ids_for(store, m);
    let many = ids.len() > 1;
    let (id, unread, flagged, pinned, focused) = (m.id, m.unread, m.flagged, m.pinned, m.focused);
    let each = |ids: &Vec<i64>| ids.clone();
    let mut items = vec![
        {
            let ids = each(&ids);
            MenuItem::action(t("Archive"), Some(icons::ARCHIVE), move || {
                store.move_messages(ids.clone(), MoveTarget::Role("archive"))
            })
        },
        {
            let ids = each(&ids);
            MenuItem::danger(t("Delete"), Some(icons::TRASH), move || {
                store.delete_messages(ids.clone())
            })
        },
        {
            let ids = each(&ids);
            MenuItem::action(t("Move to inbox"), Some(icons::INBOX), move || {
                store.move_messages(ids.clone(), MoveTarget::Role("inbox"))
            })
        },
        {
            let ids = each(&ids);
            MenuItem::action(t("Mark as junk"), Some(icons::FOLDER_SHARE), move || {
                store.move_messages(ids.clone(), MoveTarget::Role("junk"))
            })
        },
        MenuItem::Divider,
        {
            let ids = each(&ids);
            MenuItem::action(
                t(if unread {
                    "Mark as read"
                } else {
                    "Mark as unread"
                }),
                Some(icons::MAIL_OPENED),
                move || {
                    ids.iter()
                        .for_each(|id| store.set_flags(*id, Some(!unread), None, None))
                },
            )
        },
        {
            let ids = each(&ids);
            MenuItem::action(
                t(if flagged { "Remove flag" } else { "Flag" }),
                Some(icons::FLAG),
                move || {
                    ids.iter()
                        .for_each(|id| store.set_flags(*id, None, Some(!flagged), None))
                },
            )
        },
    ];
    if many {
        return items;
    }
    let tomorrow = snooze_times()[1].1;
    items.extend([
        MenuItem::action(
            t(if pinned { "Unpin" } else { "Pin" }),
            Some(icons::PIN),
            move || store.set_flags(id, None, None, Some(!pinned)),
        ),
        MenuItem::action(t("Snooze until tomorrow"), Some(icons::CLOCK), move || {
            store.snooze(id, Some(tomorrow))
        }),
        MenuItem::Divider,
        MenuItem::danger(
            t("Sweep: delete all from this sender"),
            Some(icons::SPARKLES),
            move || store.sweep(id),
        ),
    ]);
    if store.untracked_setting("focused_inbox").as_deref() != Some("off") {
        items.push(MenuItem::action(
            t(if focused {
                "Always move sender to Other"
            } else {
                "Always move sender to Focused"
            }),
            None,
            move || store.set_sender_focus(id, !focused),
        ));
    }
    items.push(MenuItem::danger(
        t("Block sender"),
        Some(icons::BAN),
        move || store.block_sender(id, false),
    ));
    if !personal(&m.from_address) {
        let domain = crate::brands::domain_of(&m.from_address);
        items.push(MenuItem::danger(
            tf("Block everyone at {{domain}}", &[("domain", &domain)]),
            Some(icons::BAN),
            move || store.block_sender(id, true),
        ));
    }
    let summary = m.clone();
    items.push(MenuItem::action(
        t("View source"),
        Some(icons::CODE),
        move || store.source_of.set(Some(id)),
    ));
    items.push(MenuItem::action(
        t("Save as file…"),
        Some(icons::DEVICE_FLOPPY),
        move || save_message(store, &summary),
    ));
    items
}

#[cfg(test)]
mod tests {
    #[test]
    fn shared_mail_services_are_never_blocked_whole() {
        assert!(super::personal("a@gmail.com") && super::personal("a@yahoo.co.uk"));
        assert!(!super::personal("news@shop.example"));
    }
}
