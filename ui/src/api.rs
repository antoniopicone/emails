//! Everything the interface asks of the mail engine, one typed function per command.

use serde_json::json;

use crate::model::*;
use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

pub async fn app_info() -> R<AppInfo> {
    call("app_info").await
}

pub async fn list_accounts() -> R<Vec<Account>> {
    call("list_accounts").await
}
pub async fn add_account(account: &NewAccount) -> R<Account> {
    invoke(
        "add_account",
        &json!({ "account": crate::tauri_value(account) }),
    )
    .await
}
pub async fn oauth_sign_in(provider: &str, address: &str, display_name: &str) -> R<Account> {
    invoke(
        "oauth_sign_in",
        &json!({ "provider": provider, "address": address, "displayName": display_name }),
    )
    .await
}
pub async fn sign_in_providers() -> R<Vec<String>> {
    call("sign_in_providers").await
}
pub async fn remove_account(id: i64) -> R<()> {
    invoke("remove_account", &json!({ "id": id })).await
}
pub async fn update_account(id: i64, display_name: &str, label: &str) -> R<()> {
    invoke("update_account", &json!({ "id": id, "displayName": display_name, "label": label })).await
}
pub async fn reorder_accounts(ids: &[i64]) -> R<()> {
    invoke("reorder_accounts", &json!({ "ids": ids })).await
}
pub async fn sender_logo(address: &str) -> R<Option<String>> {
    invoke("sender_logo", &json!({ "address": address })).await
}
pub async fn sync_now() -> R<()> {
    call("sync_now").await
}

pub async fn list_folders() -> R<Vec<Folder>> {
    call("list_folders").await
}
pub async fn set_favorite(folder_id: i64, favorite: bool) -> R<()> {
    invoke(
        "set_favorite",
        &json!({ "folderId": folder_id, "favorite": favorite }),
    )
    .await
}
pub async fn mark_folder_read(folder_id: i64) -> R<()> {
    invoke("mark_folder_read", &json!({ "folderId": folder_id })).await
}
pub async fn list_messages(
    folder_id: i64,
    focused: Option<bool>,
    limit: u32,
    offset: u32,
    only: Option<&str>,
) -> R<Vec<MessageSummary>> {
    invoke("list_messages", &json!({ "folderId": folder_id, "focused": focused, "limit": limit, "offset": offset, "only": only })).await
}
pub async fn list_pinned(folder_id: i64, focused: Option<bool>) -> R<Vec<MessageSummary>> {
    invoke(
        "list_pinned",
        &json!({ "folderId": folder_id, "focused": focused }),
    )
    .await
}
pub async fn search(query: &str, filters: &SearchFilters) -> R<Vec<MessageSummary>> {
    invoke(
        "search_messages",
        &json!({ "query": query, "filters": crate::tauri_value(filters) }),
    )
    .await
}
pub async fn search_server(query: &str, account_id: Option<i64>) -> R<u32> {
    invoke(
        "search_server",
        &json!({ "query": query, "accountId": account_id }),
    )
    .await
}
pub async fn get_message(id: i64) -> R<MessageDetail> {
    invoke("get_message", &json!({ "id": id })).await
}
pub async fn thread_messages(id: i64) -> R<Vec<MessageSummary>> {
    invoke("thread_messages", &json!({ "id": id })).await
}

/// Change read, flagged or pinned; `None` leaves that flag as it is.
pub async fn set_flags(
    id: i64,
    unread: Option<bool>,
    flagged: Option<bool>,
    pinned: Option<bool>,
) -> R<()> {
    invoke(
        "set_flags",
        &json!({ "id": id, "unread": unread, "flagged": flagged, "pinned": pinned }),
    )
    .await
}
pub async fn move_messages(ids: &[i64], target: &MoveTarget) -> R<Vec<i64>> {
    let (folder, role) = match target {
        MoveTarget::Folder(id) => (Some(*id), None),
        MoveTarget::Role(role) => (None, Some(*role)),
    };
    invoke(
        "move_messages",
        &json!({ "ids": ids, "folderId": folder, "role": role }),
    )
    .await
}
pub async fn delete_messages(ids: &[i64]) -> R<Vec<i64>> {
    invoke("delete_messages", &json!({ "ids": ids })).await
}
pub async fn undo_moves(ops: &[i64]) -> R<u32> {
    invoke("undo_moves", &json!({ "ops": ops })).await
}
pub async fn sweep(id: i64) -> R<Vec<i64>> {
    invoke("sweep", &json!({ "id": id })).await
}
pub async fn set_categories(id: i64, categories: &[String]) -> R<()> {
    invoke(
        "set_categories",
        &json!({ "id": id, "categories": categories }),
    )
    .await
}
pub async fn snooze(id: i64, until: Option<i64>) -> R<()> {
    invoke("snooze", &json!({ "id": id, "until": until })).await
}
pub async fn block_sender(id: i64, whole_domain: bool) -> R<Vec<i64>> {
    invoke(
        "block_sender",
        &json!({ "id": id, "wholeDomain": whole_domain }),
    )
    .await
}
pub async fn set_sender_focus(id: i64, focused: bool) -> R<()> {
    invoke("set_sender_focus", &json!({ "id": id, "focused": focused })).await
}

pub async fn send_message(draft: &Outgoing) -> R<i64> {
    invoke(
        "send_message",
        &json!({ "draft": crate::tauri_value(draft) }),
    )
    .await
}
pub async fn cancel_send(id: i64) -> R<bool> {
    invoke("cancel_send", &json!({ "id": id })).await
}
pub async fn save_draft(
    id: Option<i64>,
    account_id: i64,
    content: &str,
    message_id: Option<&str>,
) -> R<i64> {
    invoke(
        "save_draft",
        &json!({ "id": id, "accountId": account_id, "content": content, "messageId": message_id }),
    )
    .await
}
pub async fn list_drafts() -> R<Vec<LocalDraft>> {
    call("list_drafts").await
}
pub async fn delete_draft(id: i64) -> R<()> {
    invoke("delete_draft", &json!({ "id": id })).await
}
/// "posted", "mailed" or "opened".
pub async fn unsubscribe(id: i64) -> R<String> {
    invoke("unsubscribe", &json!({ "id": id })).await
}
pub async fn suggest_contacts(typed: &str) -> R<Vec<Contact>> {
    invoke("suggest_contacts", &json!({ "typed": typed })).await
}
/// The engine shows the file dialog and accepts only what was chosen there.
pub async fn pick_files() -> R<Vec<String>> {
    call("pick_attachments").await
}
pub async fn open_picked_file(path: &str) -> R<()> {
    invoke("open_picked_file", &json!({ "path": path })).await
}
pub async fn save_attachment(id: i64, index: usize, name: &str) -> R<bool> {
    invoke(
        "save_attachment",
        &json!({ "id": id, "index": index, "name": name }),
    )
    .await
}
pub async fn open_attachment(id: i64, index: usize, name: &str) -> R<()> {
    invoke(
        "open_attachment",
        &json!({ "id": id, "index": index, "name": name }),
    )
    .await
}
pub async fn save_message(id: i64, name: &str) -> R<bool> {
    invoke("save_message", &json!({ "id": id, "name": name })).await
}
pub async fn message_source(id: i64) -> R<String> {
    invoke("message_source", &json!({ "id": id })).await
}

pub async fn list_signatures() -> R<Vec<Signature>> {
    call("list_signatures").await
}
pub async fn save_signature(signature: &Signature) -> R<i64> {
    invoke(
        "save_signature",
        &json!({ "signature": crate::tauri_value(signature) }),
    )
    .await
}
pub async fn delete_signature(id: i64) -> R<()> {
    invoke("delete_signature", &json!({ "id": id })).await
}
pub async fn signature_defaults() -> R<Vec<SignatureDefaults>> {
    call("signature_defaults").await
}
pub async fn set_signature_defaults(defaults: &SignatureDefaults) -> R<()> {
    invoke(
        "set_signature_defaults",
        &json!({ "defaults": crate::tauri_value(defaults) }),
    )
    .await
}

pub async fn list_rules() -> R<Vec<Rule>> {
    call("list_rules").await
}
pub async fn save_rule(rule: &Rule) -> R<i64> {
    invoke("save_rule", &json!({ "rule": crate::tauri_value(rule) })).await
}
pub async fn delete_rule(id: i64) -> R<()> {
    invoke("delete_rule", &json!({ "id": id })).await
}

pub async fn interface_ready() -> R<()> {
    call("interface_ready").await
}
pub async fn mark_ready() -> R<()> {
    call("mark_ready").await
}
pub async fn get_setting(key: &str) -> R<Option<String>> {
    invoke("get_setting", &json!({ "key": key })).await
}
pub async fn set_setting(key: &str, value: &str) -> R<()> {
    invoke("set_setting", &json!({ "key": key, "value": value })).await
}
/// Only web addresses: the engine refuses anything else.
pub async fn open_link(url: &str) -> R<()> {
    invoke("open_link", &json!({ "url": url })).await
}
