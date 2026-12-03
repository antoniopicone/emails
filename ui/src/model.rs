//! Shapes exchanged with the mail engine (src-tauri/src/model.rs). Roles, kinds and
//! phases stay strings, so a value added in the engine never breaks the interface.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: i64,
    pub address: String,
    pub display_name: String,
    /// Shown in the sidebar in place of the address; empty when there is none.
    #[serde(default)]
    pub label: String,
    /// "gmail", "outlook" or "imap".
    pub kind: String,
    /// The mail server whose sender checks this account trusts; None until enough mail was seen.
    pub auth_server: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: i64,
    pub account_id: i64,
    pub name: String,
    /// "inbox", "drafts", "sent", "trash", "junk", "archive" or "custom".
    pub role: String,
    pub favorite: bool,
    pub unread: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub id: i64,
    pub account_id: i64,
    pub folder_id: i64,
    pub folder_name: String,
    pub account_address: String,
    pub from_name: String,
    pub from_address: String,
    pub to: String,
    pub subject: String,
    pub preview: String,
    /// Unix seconds, UTC.
    pub date: i64,
    pub unread: bool,
    pub flagged: bool,
    pub pinned: bool,
    pub focused: bool,
    pub has_attachment: bool,
    pub categories: Vec<String>,
    pub snoozed_until: Option<i64>,
    /// The mail server's sender checks, such as "id=mx.example.com;spf=pass;dkim=pass;dmarc=fail".
    pub auth: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub mime_type: String,
    pub size: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetail {
    #[serde(flatten)]
    pub summary: MessageSummary,
    pub cc: String,
    /// Sanitised HTML, when the message has an HTML part.
    pub html: Option<String>,
    pub plain: String,
    pub attachments: Vec<Attachment>,
    pub message_id_header: Option<String>,
    pub references: Option<String>,
    pub to_addresses: String,
    pub cc_addresses: String,
    /// "one-click", "mail" or "link".
    pub unsubscribe: Option<String>,
    pub unsubscribe_to: Option<String>,
}

impl std::ops::Deref for MessageDetail {
    type Target = MessageSummary;
    fn deref(&self) -> &MessageSummary {
        &self.summary
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchFilters {
    pub account_id: Option<i64>,
    pub has_attachment: bool,
    /// "any", "past-year", "older-1y", "older-2y" or "custom".
    pub date: String,
    pub after: Option<i64>,
    pub before: Option<i64>,
}

impl Default for SearchFilters {
    fn default() -> Self {
        SearchFilters {
            account_id: None,
            has_attachment: false,
            date: "any".into(),
            after: None,
            before: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSettings {
    pub host: String,
    pub port: u16,
    /// "tls", "starttls" or "none".
    pub security: String,
    pub username: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    pub address: String,
    pub display_name: String,
    pub password: String,
    pub imap: Option<ServerSettings>,
    pub smtp: Option<ServerSettings>,
}

#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardItem {
    pub index: usize,
    pub name: String,
    pub size: i64,
}

#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Forwarded {
    pub message_id: i64,
    pub items: Vec<ForwardItem>,
}

/// A message being written. Stored as JSON in the engine's drafts table, in the
/// same shape the earlier interface used, so drafts carry over.
#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    pub account_id: i64,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub html: String,
    pub quote: String,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub attachments: Vec<String>,
    pub is_reply: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forwarded: Option<Forwarded>,
    /// Unix seconds of the last save; not part of what is stored.
    #[serde(skip)]
    pub updated_at: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDraft {
    pub id: i64,
    pub account_id: i64,
    pub content: String,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardedFiles {
    pub message_id: i64,
    pub indexes: Vec<usize>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineImage {
    pub cid: String,
    pub data_url: String,
}

/// What is handed to the engine to send.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outgoing {
    pub account_id: i64,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub html: String,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub attachments: Vec<String>,
    pub forwarded: Option<ForwardedFiles>,
    pub inline_images: Vec<InlineImage>,
    pub send_at: i64,
}

#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Signature {
    pub id: i64,
    pub name: String,
    pub html: String,
    /// "text", "left", "above" or "below".
    pub layout: String,
    /// The picture as a data URL, or empty.
    pub image: String,
    pub raw_html: bool,
}

#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureDefaults {
    pub account_id: i64,
    pub new_id: Option<i64>,
    pub reply_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub name: String,
    pub address: String,
}

#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub from_contains: String,
    pub subject_contains: String,
    /// "move", "category", "flag", "read" or "delete".
    pub action: String,
    pub target: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendFailed {
    #[allow(dead_code)]
    pub id: i64,
    pub subject: String,
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub account_id: i64,
    /// "folders", "headers", "bodies", "idle" or "error".
    pub phase: String,
    pub done: u64,
    pub total: u64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub schema_version: i64,
    pub data_dir: String,
    pub cipher: String,
    pub system_font: String,
    pub system_font_light: bool,
}

/// Where to move messages: a folder, or a role such as "archive".
#[derive(Clone, Debug, PartialEq)]
pub enum MoveTarget {
    Folder(i64),
    Role(&'static str),
}
