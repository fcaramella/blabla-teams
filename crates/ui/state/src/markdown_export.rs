//! Export a chat, channel, or channel thread to clean Markdown for the clipboard.

use std::collections::HashMap;

use chrono::Local;
use store::MessageRecord;

use crate::app_state::{AppState, selection_for, selection_title};
use crate::people::local_names;
use crate::rows::message_text;

pub const DEFAULT_EXPORT_LIMIT: usize = 200;
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M";

/// Formats non-deleted `records` in chronological order as Markdown.
/// Returns `None` if there are no non-deleted messages to export.
pub fn format_markdown(
    title: &str,
    records: &[MessageRecord],
    names: &HashMap<String, String>,
) -> Option<String> {
    let mut visible: Vec<&MessageRecord> =
        records.iter().filter(|record| !record.deleted).collect();
    if visible.is_empty() {
        return None;
    }
    visible.sort_by_key(|record| record.created_at);

    let mut out = format!("# {title}\n\n");
    for record in visible {
        let raw_author = record
            .sender_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                record
                    .sender_id
                    .as_deref()
                    .and_then(|id| names.get(id).map(String::as_str))
            })
            .unwrap_or("Unknown");
        let author = app_base::contact_aliases::resolve(record.sender_id.as_deref(), raw_author);
        let time = record.created_at.with_timezone(&Local).format(TIME_FORMAT);
        let body = message_text(record);
        out.push_str(&format!("### {author} — {time}\n{body}\n\n"));
    }
    Some(out)
}

/// Loads up to `limit` messages of a conversation (or a specific channel thread when
/// `thread_root_id` is `Some`) from local storage and formats them as Markdown.
pub fn export_conversation(
    state: &AppState,
    conversation_id: &str,
    thread_root_id: Option<&str>,
    limit: usize,
) -> Option<String> {
    let title = selection_for(&state.sidebar, conversation_id)
        .as_ref()
        .map(|selection| selection_title(&state.sidebar, selection))
        .unwrap_or_else(|| "Chat".to_owned());
    let records = match thread_root_id {
        Some(root_id) => state
            .store
            .thread_messages(conversation_id, root_id)
            .unwrap_or_default(),
        None => state
            .store
            .messages(conversation_id, None, limit)
            .unwrap_or_default(),
    };
    format_markdown(&title, &records, &local_names(state))
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};

    use super::*;

    fn message(id: &str, minute: u32, sender_id: &str, sender: &str, html: &str) -> MessageRecord {
        MessageRecord {
            conversation_id: "19:chat".to_owned(),
            message_id: id.to_owned(),
            sender_id: Some(sender_id.to_owned()),
            sender_name: Some(sender.to_owned()),
            created_at: Utc.with_ymd_and_hms(2026, 12, 28, 9, minute, 0).unwrap(),
            body_html: html.to_owned(),
            attachments_json: "[]".to_owned(),
            reactions_json: "[]".to_owned(),
            mentions_json: "[]".to_owned(),
            links_json: "[]".to_owned(),
            ..MessageRecord::default()
        }
    }

    #[test]
    fn formats_chronologically_skips_deleted_and_uses_aliases() {
        let mut deleted = message("m2", 2, "u1", "Ada", "<p>gone</p>");
        deleted.deleted = true;
        let records = [
            message("m3", 3, "u2", "Bob", "<p>Third</p>"),
            deleted,
            message("m1", 1, "u1", "Ada", "<p>First</p>"),
        ];
        let _ = app_base::contact_aliases::apply(app_base::contact_aliases::parse_aliases(
            "\"u1\" = \"Capitano\"",
        ));
        let md = format_markdown("Standup", &records, &HashMap::new()).unwrap();
        let _ = app_base::contact_aliases::apply(HashMap::new());

        assert!(md.starts_with("# Standup\n\n"));
        assert!(!md.contains("gone"));
        let first_pos = md.find("### Capitano — ").expect("aliased first author");
        let third_pos = md.find("### Bob — ").expect("second author");
        assert!(first_pos < third_pos);
        assert!(md.contains("First"));
        assert!(md.contains("Third"));
    }

    #[test]
    fn returns_none_when_all_messages_are_deleted_or_empty() {
        assert!(format_markdown("Empty", &[], &HashMap::new()).is_none());
        let mut deleted = message("m1", 1, "u1", "Ada", "<p>gone</p>");
        deleted.deleted = true;
        assert!(format_markdown("Empty", &[deleted], &HashMap::new()).is_none());
    }
}
