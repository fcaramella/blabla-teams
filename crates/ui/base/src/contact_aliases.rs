//! Local-only contact and chat nicknames read from `contacts.toml`.
//!
//! Aliases are applied strictly for display on this device and are never written
//! back to Teams or sent in outgoing `@mentions`.
//!
//! Default path: `~/.config/rusty-teams/contacts.toml` on Linux,
//! `~/Library/Application Support/rusty-teams/contacts.toml` on macOS,
//! `%APPDATA%\rusty-teams\contacts.toml` on Windows.
//! `RUSTY_TEAMS_CONTACTS_FILE` overrides the path.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

const CONTACTS_FILE_ENV: &str = "RUSTY_TEAMS_CONTACTS_FILE";

static ALIASES: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

/// Path to the user's `contacts.toml` file.
pub fn aliases_file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(CONTACTS_FILE_ENV).filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(path));
    }
    directories::BaseDirs::new()
        .map(|base| base.config_dir().join("rusty-teams").join("contacts.toml"))
}

/// Directories to watch for changes to `contacts.toml`: its parent folder, or the
/// closest existing ancestor while the folder does not exist yet.
pub fn watch_targets() -> Vec<PathBuf> {
    aliases_file()
        .and_then(|file| {
            file.parent().and_then(|parent| {
                parent
                    .ancestors()
                    .find(|path| path.is_dir())
                    .map(Path::to_owned)
            })
        })
        .into_iter()
        .collect()
}

/// Parses flat TOML `key = "value"` lines into a lowercased-key alias map.
///
/// Supports optional `[section]` headers, `#` comments, double-quoted keys/values
/// with `\"` and `\\` escapes, single-quoted keys/values, and bare entries.
pub fn parse_aliases(text: &str) -> HashMap<String, String> {
    let mut aliases = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((raw_key, raw_value)) = split_key_value(line) else {
            continue;
        };
        let key = unquote_key(raw_key.trim()).trim().to_lowercase();
        let value = unquote_value(raw_value.trim()).trim().to_owned();
        if key.is_empty() || value.is_empty() {
            continue;
        }
        aliases.insert(key, value);
    }
    aliases
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        match in_quote {
            Some(quote) => {
                if escaped {
                    escaped = false;
                } else if quote == '"' && ch == '\\' {
                    escaped = true;
                } else if ch == quote {
                    in_quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => in_quote = Some(ch),
                '=' => return Some((&line[..index], &line[index + 1..])),
                '#' => return None,
                _ => {}
            },
        }
    }
    None
}

fn unquote_key(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix('"') {
        return unescape_double_quoted(rest);
    }
    if let Some(rest) = raw.strip_prefix('\'') {
        return rest.split('\'').next().unwrap_or_default().to_owned();
    }
    raw.to_owned()
}

fn unquote_value(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix('"') {
        return unescape_double_quoted(rest);
    }
    if let Some(rest) = raw.strip_prefix('\'') {
        return rest.split('\'').next().unwrap_or_default().to_owned();
    }
    raw.split_once(" #")
        .map_or(raw, |(value, _)| value)
        .trim()
        .to_owned()
}

fn unescape_double_quoted(rest: &str) -> String {
    let mut out = String::with_capacity(rest.len());
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => break,
            },
            '"' => break,
            other => out.push(other),
        }
    }
    out
}

/// Reads and parses `contacts.toml`. Returns an empty map if missing or unreadable.
pub fn read_file() -> HashMap<String, String> {
    let Some(path) = aliases_file() else {
        return HashMap::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    parse_aliases(&text)
}

/// Replaces the active alias map when `aliases` differ. Returns `true` if changed.
pub fn apply(aliases: HashMap<String, String>) -> bool {
    let mut guard = ALIASES.write().unwrap_or_else(PoisonError::into_inner);
    if guard.as_ref() == Some(&aliases) {
        return false;
    }
    *guard = Some(aliases);
    true
}

fn lookup<'a>(map: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return None;
    }
    map.get(&trimmed.to_lowercase()).map(String::as_str)
}

fn resolve_in(map: &HashMap<String, String>, user_id: Option<&str>, name: &str) -> String {
    if map.is_empty() {
        return name.to_owned();
    }
    if let Some(id) = user_id
        && let Some(alias) = lookup(map, id)
    {
        return alias.to_owned();
    }
    if let Some(alias) = lookup(map, name) {
        return alias.to_owned();
    }
    name.to_owned()
}

fn resolve_with_email_in(
    map: &HashMap<String, String>,
    user_id: Option<&str>,
    email: Option<&str>,
    name: &str,
) -> String {
    if map.is_empty() {
        return name.to_owned();
    }
    if let Some(id) = user_id
        && let Some(alias) = lookup(map, id)
    {
        return alias.to_owned();
    }
    if let Some(email) = email
        && let Some(alias) = lookup(map, email)
    {
        return alias.to_owned();
    }
    if let Some(alias) = lookup(map, name) {
        return alias.to_owned();
    }
    name.to_owned()
}

fn resolve_member_summary_in(
    map: &HashMap<String, String>,
    summary: &str,
    members: &[(Option<&str>, &str)],
) -> String {
    if map.is_empty() {
        return summary.to_owned();
    }
    if let Some(alias) = lookup(map, summary) {
        return alias.to_owned();
    }
    summary
        .split(", ")
        .map(|part| {
            let user_id = members.iter().find_map(|(id, display_name)| {
                display_name
                    .trim()
                    .eq_ignore_ascii_case(part.trim())
                    .then_some(*id)
                    .flatten()
            });
            resolve_in(map, user_id, part)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Resolves a display name using the active aliases, checking `user_id` before `name`.
pub fn resolve(user_id: Option<&str>, name: &str) -> String {
    let guard = ALIASES.read().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(map) if !map.is_empty() => resolve_in(map, user_id, name),
        _ => name.to_owned(),
    }
}

/// Resolves a display name checking `user_id`, then `email`, then `name`.
pub fn resolve_with_email(user_id: Option<&str>, email: Option<&str>, name: &str) -> String {
    let guard = ALIASES.read().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(map) if !map.is_empty() => resolve_with_email_in(map, user_id, email, name),
        _ => name.to_owned(),
    }
}

/// Returns the active alias matching `user_id`, `email`, or `name`, if any.
pub fn current_alias(
    user_id: Option<&str>,
    email: Option<&str>,
    name: Option<&str>,
) -> Option<String> {
    let guard = ALIASES.read().unwrap_or_else(PoisonError::into_inner);
    let map = guard.as_ref()?;
    if map.is_empty() {
        return None;
    }
    user_id
        .and_then(|id| lookup(map, id))
        .or_else(|| email.and_then(|email| lookup(map, email)))
        .or_else(|| name.and_then(|name| lookup(map, name)))
        .map(str::to_owned)
}

fn quote_toml(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Updates `contacts.toml` contents to set or clear a contact's alias while
/// preserving comments and unrelated lines.
pub fn update_aliases_text(
    existing: &str,
    match_keys: &[&str],
    write_key: &str,
    alias: Option<&str>,
) -> String {
    let normalized_keys: Vec<String> = match_keys
        .iter()
        .map(|key| key.trim().to_lowercase())
        .filter(|key| !key.is_empty())
        .collect();
    let cleaned_alias = alias.map(str::trim).filter(|value| !value.is_empty());
    let mut lines = Vec::new();
    let mut replaced = false;

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        let is_match = !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('[')
            && split_key_value(trimmed).is_some_and(|(raw_key, _)| {
                let key = unquote_key(raw_key.trim()).trim().to_lowercase();
                normalized_keys.iter().any(|candidate| candidate == &key)
            });
        if is_match {
            if let Some(value) = cleaned_alias
                && !replaced
            {
                lines.push(format!("{} = {}", quote_toml(write_key), quote_toml(value)));
                replaced = true;
            }
        } else {
            lines.push(raw_line.to_owned());
        }
    }

    if let Some(value) = cleaned_alias
        && !replaced
    {
        lines.push(format!("{} = {}", quote_toml(write_key), quote_toml(value)));
    }

    if lines.is_empty() {
        String::new()
    } else {
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }
}

/// Writes or removes a contact's nickname in `contacts.toml` and applies it immediately.
pub fn set_alias(
    user_id: &str,
    email: Option<&str>,
    original_name: Option<&str>,
    alias: Option<&str>,
) -> std::io::Result<bool> {
    let path = aliases_file()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no config directory"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut match_keys: Vec<&str> = Vec::with_capacity(3);
    if !user_id.trim().is_empty() {
        match_keys.push(user_id);
    }
    if let Some(email) = email.map(str::trim).filter(|email| !email.is_empty()) {
        match_keys.push(email);
    }
    if let Some(name) = original_name.map(str::trim).filter(|name| !name.is_empty()) {
        match_keys.push(name);
    }
    let write_key = original_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(user_id);
    let updated = update_aliases_text(&existing, &match_keys, write_key, alias);
    std::fs::write(&path, &updated)?;
    Ok(apply(parse_aliases(&updated)))
}

/// Resolves a comma-separated group member summary (e.g. `"Mario Rossi, Anna Bianchi"`).
pub fn resolve_member_summary(summary: &str, members: &[(Option<&str>, &str)]) -> String {
    let guard = ALIASES.read().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(map) if !map.is_empty() => resolve_member_summary_in(map, summary, members),
        _ => summary.to_owned(),
    }
}

/// Parses `contacts.toml` preserving original key casing, sorted alphabetically.
fn parse_entries_ordered(text: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((raw_key, raw_value)) = split_key_value(line) else {
            continue;
        };
        let key = unquote_key(raw_key.trim()).trim().to_owned();
        let value = unquote_value(raw_value.trim()).trim().to_owned();
        if key.is_empty() || value.is_empty() {
            continue;
        }
        if let Some(existing) = entries
            .iter_mut()
            .find(|(existing_key, _)| existing_key.eq_ignore_ascii_case(&key))
        {
            *existing = (key, value);
        } else {
            entries.push((key, value));
        }
    }
    entries.sort_by(|left, right| left.0.to_lowercase().cmp(&right.0.to_lowercase()));
    entries
}

/// Lists all saved `(key, alias)` pairs from `contacts.toml` (falling back to the active
/// in-memory map if the file cannot be read), sorted by key.
pub fn list_entries() -> Vec<(String, String)> {
    if let Some(path) = aliases_file()
        && let Ok(text) = std::fs::read_to_string(path)
    {
        return parse_entries_ordered(&text);
    }
    let guard = ALIASES.read().unwrap_or_else(PoisonError::into_inner);
    let Some(map) = guard.as_ref() else {
        return Vec::new();
    };
    let mut entries: Vec<(String, String)> = map
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    entries
}

/// Removes an entry matching `key` from `contacts.toml` and refreshes the active map.
pub fn remove_key(key: &str) -> std::io::Result<bool> {
    let path = aliases_file()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no config directory"))?;
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let updated = update_aliases_text(&existing, &[key], key, None);
    std::fs::write(&path, &updated)?;
    Ok(apply(parse_aliases(&updated)))
}

/// True when a contact's active local alias matches `query` (case-insensitive substring or all
/// whitespace-separated words).
pub fn matches_query(user_id: Option<&str>, email: Option<&str>, name: &str, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return false;
    }
    let Some(alias) = current_alias(user_id, email, Some(name)) else {
        return false;
    };
    let haystack = alias.to_lowercase();
    haystack.contains(&needle)
        || needle
            .split_whitespace()
            .all(|word| haystack.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_single_quoted_escaped_and_section_headers() {
        let text = r#"
# comment
[contacts]
"Mario Rossi" = "Il \"Boss\""
'Anna Bianchi' = 'Regina dei PPT'
8:orgid:abc-123 = "Agente \\ Segreto" # trailing comment
"empty" = "   "
"" = "Ignored"
not_a_pair
"#;
        let map = parse_aliases(text);
        assert_eq!(
            map.get("mario rossi").map(String::as_str),
            Some("Il \"Boss\"")
        );
        assert_eq!(
            map.get("anna bianchi").map(String::as_str),
            Some("Regina dei PPT")
        );
        assert_eq!(
            map.get("8:orgid:abc-123").map(String::as_str),
            Some("Agente \\ Segreto")
        );
        assert!(!map.contains_key("empty"));
        assert!(!map.contains_key(""));
    }

    #[test]
    fn resolves_user_id_before_email_before_name_case_insensitively() {
        let map = parse_aliases(
            r#"
"8:orgid:1" = "ID Alias"
"mario.rossi@example.com" = "Email Alias"
"Mario Rossi" = "Name Alias"
"#,
        );
        assert_eq!(
            resolve_with_email_in(
                &map,
                Some("8:ORGID:1"),
                Some("mario.rossi@example.com"),
                "Mario Rossi"
            ),
            "ID Alias"
        );
        assert_eq!(
            resolve_with_email_in(
                &map,
                Some("8:orgid:2"),
                Some("MARIO.ROSSI@example.com"),
                "Mario Rossi"
            ),
            "Email Alias"
        );
        assert_eq!(
            resolve_with_email_in(&map, None, None, "mario rossi"),
            "Name Alias"
        );
        assert_eq!(resolve_in(&map, None, "Sconosciuto"), "Sconosciuto");
    }

    #[test]
    fn resolves_member_summary_by_whole_summary_or_member() {
        let map = parse_aliases(
            r#"
"8:orgid:1" = "Boss"
"Anna Bianchi" = "Anna B"
"#,
        );
        let members = [
            (Some("8:orgid:1"), "Mario Rossi"),
            (Some("8:orgid:2"), "Anna Bianchi"),
            (None, "Luca Verdi"),
        ];
        assert_eq!(
            resolve_member_summary_in(&map, "Mario Rossi, Anna Bianchi, Luca Verdi", &members),
            "Boss, Anna B, Luca Verdi"
        );

        let whole = parse_aliases(r#""Mario Rossi, Anna Bianchi" = "Duo Dinamico""#);
        assert_eq!(
            resolve_member_summary_in(&whole, "Mario Rossi, Anna Bianchi", &members),
            "Duo Dinamico"
        );
    }

    #[test]
    fn empty_map_returns_original_name_unchanged() {
        let map = HashMap::new();
        assert_eq!(
            resolve_in(&map, Some("8:orgid:1"), "Mario Rossi"),
            "Mario Rossi"
        );
        assert_eq!(
            resolve_with_email_in(&map, Some("8:orgid:1"), Some("a@b.c"), "Mario Rossi"),
            "Mario Rossi"
        );
        assert_eq!(
            resolve_member_summary_in(&map, "Mario Rossi, Anna Bianchi", &[]),
            "Mario Rossi, Anna Bianchi"
        );
    }

    #[test]
    fn apply_reports_changes_and_resets_cleanly() {
        let map = parse_aliases("\"test-user-alias\" = \"Alias\"");
        let _ = apply(HashMap::new());
        assert!(apply(map.clone()));
        assert!(!apply(map));
        assert_eq!(resolve(Some("test-user-alias"), "Original"), "Alias");
        assert!(apply(HashMap::new()));
        assert_eq!(resolve(Some("test-user-alias"), "Original"), "Original");
    }

    #[test]
    fn updates_deduplicates_clears_and_escapes_aliases_text() {
        let initial = "# header\n\"Mario Rossi\" = \"Old\"\n\"Anna Bianchi\" = \"Keep\"\n";
        let updated = update_aliases_text(
            initial,
            &["8:orgid:1", "mario rossi"],
            "Mario Rossi",
            Some("Il \"Boss\" \\ 1"),
        );
        assert_eq!(
            updated,
            "# header\n\"Mario Rossi\" = \"Il \\\"Boss\\\" \\\\ 1\"\n\"Anna Bianchi\" = \"Keep\"\n"
        );

        let duped = "# header\n\"8:orgid:1\" = \"By ID\"\n\"Mario Rossi\" = \"By Name\"\n";
        let deduped = update_aliases_text(
            duped,
            &["8:orgid:1", "Mario Rossi"],
            "Mario Rossi",
            Some("Single"),
        );
        assert_eq!(deduped, "# header\n\"Mario Rossi\" = \"Single\"\n");

        let cleared = update_aliases_text(
            "# header\n\"Mario Rossi\" = \"Boss\"\n\"Anna Bianchi\" = \"Keep\"\n",
            &["Mario Rossi"],
            "Mario Rossi",
            Some("   "),
        );
        assert_eq!(cleared, "# header\n\"Anna Bianchi\" = \"Keep\"\n");

        let appended = update_aliases_text("# header\n", &["Luca Verdi"], "Luca Verdi", Some("Lu"));
        assert_eq!(appended, "# header\n\"Luca Verdi\" = \"Lu\"\n");
    }

    #[test]
    fn lists_entries_ordered_and_matches_alias_queries() {
        let entries = parse_entries_ordered(
            "# c\n\"Zoe\" = \"Z\"\n\"Anna Rossi\" = \"Regina PPT\"\n\"zoe\" = \"Z2\"\n",
        );
        assert_eq!(
            entries,
            vec![
                ("Anna Rossi".to_owned(), "Regina PPT".to_owned()),
                ("zoe".to_owned(), "Z2".to_owned()),
            ]
        );
        let _ = apply(parse_aliases("\"8:orgid:42\" = \"Capo Supremo\""));
        assert!(matches_query(Some("8:orgid:42"), None, "Mario", "capo"));
        assert!(matches_query(
            Some("8:orgid:42"),
            None,
            "Mario",
            "supremo capo"
        ));
        assert!(!matches_query(Some("8:orgid:42"), None, "Mario", "mario"));
        assert!(!matches_query(Some("8:orgid:42"), None, "Mario", "   "));
        let _ = apply(HashMap::new());
    }
}
