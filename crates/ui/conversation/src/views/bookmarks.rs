//! Slack-style local bookmark bar under the chat/channel header.
//!
//! Stores per-conversation links (or quick pinned notes when no URL is given) in the local
//! SQLite metadata table (`chat.bookmarks.<conversation_id>`), so teams can keep Jira, PRs,
//! Figma or runbooks one click away without touching SharePoint.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{Dialog, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use super::widgets::icon;
use crate::app_state::AppState;
use crate::i18n::tr;
use crate::theme;

const META_PREFIX: &str = "chat.bookmarks.";
const BAR_HEIGHT: f32 = 30.;
const DIALOG_WIDTH: f32 = 380.;
const MAX_TITLE_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

fn meta_key(conversation_id: &str) -> String {
    format!("{META_PREFIX}{conversation_id}")
}

/// Normalizes a user-entered bookmark URL. Accepts `http://` / `https://`, prepends `https://`
/// for bare domains (`example.com/path`), allows empty string for plain notes, and rejects
/// unsafe schemes such as `javascript:` or `file:`.
pub fn normalize_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(trimmed.to_owned());
    }
    if lower.contains(':') && !lower.starts_with("localhost:") {
        return Err(tr("conversation.bookmarks.bad_url"));
    }
    if trimmed.contains(char::is_whitespace)
        || (!trimmed.contains('.') && !lower.starts_with("localhost"))
    {
        return Err(tr("conversation.bookmarks.bad_url"));
    }
    Ok(format!("https://{trimmed}"))
}

pub fn load(store: &store::Store, conversation_id: &str) -> Vec<Bookmark> {
    let Some(raw) = store.meta(&meta_key(conversation_id)).ok().flatten() else {
        return Vec::new();
    };
    parse_bookmarks(&raw)
}

fn parse_bookmarks(raw: &str) -> Vec<Bookmark> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|item| {
            let title = item.get("title")?.as_str()?.trim().to_owned();
            if title.is_empty() {
                return None;
            }
            let url = item
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            Some(Bookmark { title, url })
        })
        .collect()
}

fn serialize_bookmarks(bookmarks: &[Bookmark]) -> String {
    let items: Vec<Value> = bookmarks
        .iter()
        .map(|bookmark| json!({ "title": bookmark.title, "url": bookmark.url }))
        .collect();
    Value::Array(items).to_string()
}

fn save(store: &store::Store, conversation_id: &str, bookmarks: &[Bookmark]) {
    let key = meta_key(conversation_id);
    if bookmarks.is_empty() {
        let _ = store.set_meta(&key, "");
        return;
    }
    if let Err(error) = store.set_meta(&key, &serialize_bookmarks(bookmarks)) {
        log::warn!("saving bookmarks failed: {error}");
    }
}

fn truncate_title(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.chars().count() <= MAX_TITLE_CHARS {
        return trimmed.to_owned();
    }
    trimmed.chars().take(MAX_TITLE_CHARS).collect()
}

struct AddBookmarkForm {
    title: Entity<InputState>,
    url: Entity<InputState>,
    error: Option<String>,
}

impl Render for AddBookmarkForm {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap(px(10.))
            .child(
                v_flex()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(theme::text_small())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text_soft())
                            .child(tr("conversation.bookmarks.title_label")),
                    )
                    .child(Input::new(&self.title)),
            )
            .child(
                v_flex()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(theme::text_small())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text_soft())
                            .child(tr("conversation.bookmarks.url_label")),
                    )
                    .child(Input::new(&self.url)),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    div()
                        .text_size(theme::text_small())
                        .text_color(theme::red_soft())
                        .child(error),
                )
            })
    }
}

pub fn open_add_bookmark_dialog(
    app: Entity<AppState>,
    conversation_id: String,
    window: &mut Window,
    cx: &mut App,
) {
    let title_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(tr("conversation.bookmarks.title_placeholder"))
    });
    let url_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(tr("conversation.bookmarks.url_placeholder"))
    });
    let form = cx.new(|_| AddBookmarkForm {
        title: title_input,
        url: url_input,
        error: None,
    });
    window.open_dialog(cx, move |dialog: Dialog, _, _| {
        let save_form = form.clone();
        let save_app = app.clone();
        let save_conv = conversation_id.clone();
        let body_form = form.clone();
        dialog
            .title(tr("conversation.bookmarks.add_title"))
            .w(px(DIALOG_WIDTH))
            .child(body_form)
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("bookmark-cancel")
                            .label(tr("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("bookmark-save")
                            .primary()
                            .label(tr("common.save"))
                            .on_click(move |_, window, cx| {
                                let (raw_title, raw_url) = {
                                    let f = save_form.read(cx);
                                    (
                                        f.title.read(cx).value().to_string(),
                                        f.url.read(cx).value().to_string(),
                                    )
                                };
                                let title = truncate_title(&raw_title);
                                if title.is_empty() {
                                    save_form.update(cx, |f, cx| {
                                        f.error = Some(tr("conversation.bookmarks.empty_title"));
                                        cx.notify();
                                    });
                                    return;
                                }
                                let url = match normalize_url(&raw_url) {
                                    Ok(url) => url,
                                    Err(err) => {
                                        save_form.update(cx, |f, cx| {
                                            f.error = Some(err);
                                            cx.notify();
                                        });
                                        return;
                                    }
                                };
                                save_app.update(cx, |state, cx| {
                                    let mut items = load(&state.store, &save_conv);
                                    items.push(Bookmark { title, url });
                                    save(&state.store, &save_conv, &items);
                                    cx.notify();
                                });
                                window.close_dialog(cx);
                            }),
                    ),
            )
    });
}

/// Renders the compact local bookmark bar right under the conversation header.
pub fn render_bookmark_bar(
    app: &Entity<AppState>,
    conversation_id: &str,
    cx: &App,
) -> Option<AnyElement> {
    if conversation_id.is_empty() {
        return None;
    }
    let items = load(&app.read(cx).store, conversation_id);
    let add_app = app.clone();
    let add_conv = conversation_id.to_owned();
    let add_label = tr("conversation.bookmarks.add_chip");
    let mut row = h_flex()
        .id("chat-bookmark-bar")
        .w_full()
        .h(px(BAR_HEIGHT))
        .flex_none()
        .px(px(16.))
        .gap(px(6.))
        .items_center()
        .overflow_x_hidden()
        .bg(theme::surface())
        .border_t_1()
        .border_color(theme::border())
        .child(
            h_flex()
                .id("chat-bookmark-add")
                .flex_none()
                .gap(px(4.))
                .px(px(8.))
                .h(px(21.))
                .items_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(theme::text_small())
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::text_muted())
                .hover(|button| button.bg(theme::row_hover()).text_color(theme::text()))
                .on_click(move |_, window, cx| {
                    open_add_bookmark_dialog(add_app.clone(), add_conv.clone(), window, cx);
                })
                .child(icon(IconName::Plus, 12., theme::text_muted()))
                .child(add_label),
        );

    for (index, bookmark) in items.into_iter().enumerate() {
        let remove_app = app.clone();
        let remove_conv = conversation_id.to_owned();
        let open_url = bookmark.url.clone();
        let tooltip_text = if bookmark.url.is_empty() {
            bookmark.title.clone()
        } else {
            bookmark.url.clone()
        };
        let chip_icon = if bookmark.url.is_empty() {
            IconName::File
        } else {
            IconName::ExternalLink
        };
        let chip = h_flex()
            .id(ElementId::Name(format!("chat-bookmark-{index}").into()))
            .flex_none()
            .gap(px(4.))
            .pl(px(8.))
            .pr(px(4.))
            .h(px(21.))
            .items_center()
            .rounded(px(6.))
            .bg(theme::surface_raised())
            .border_1()
            .border_color(theme::border())
            .text_size(theme::text_small())
            .text_color(theme::text_soft())
            .when(!open_url.is_empty(), |chip| {
                chip.cursor_pointer()
                    .hover(|chip| chip.bg(theme::row_hover()).text_color(theme::text()))
                    .on_click(move |_, _, cx| {
                        app_base::open_link::open_url(cx, &open_url);
                    })
            })
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .child(icon(chip_icon, 11., theme::text_muted()))
            .child(div().max_w(px(180.)).truncate().child(bookmark.title))
            .child(
                div()
                    .id(ElementId::Name(
                        format!("chat-bookmark-remove-{index}").into(),
                    ))
                    .flex_none()
                    .size(px(15.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|btn| btn.bg(theme::row_hover()))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        remove_app.update(cx, |state, cx| {
                            let mut current = load(&state.store, &remove_conv);
                            if index < current.len() {
                                current.remove(index);
                                save(&state.store, &remove_conv, &current);
                                cx.notify();
                            }
                        });
                    })
                    .child(icon(IconName::Close, 10., theme::text_muted())),
            );
        row = row.child(chip);
    }

    Some(row.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::{Bookmark, normalize_url, parse_bookmarks, serialize_bookmarks};

    #[test]
    fn round_trips_bookmarks_and_drops_empty_titles() {
        let items = vec![
            Bookmark {
                title: "Jira Board".to_owned(),
                url: "https://example.com/board".to_owned(),
            },
            Bookmark {
                title: "Release checklist".to_owned(),
                url: String::new(),
            },
        ];
        let json = serialize_bookmarks(&items);
        assert_eq!(parse_bookmarks(&json), items);
        assert!(parse_bookmarks(r#"[{"title":"  ","url":"https://x.com"}]"#).is_empty());
        assert!(parse_bookmarks("not json").is_empty());
    }

    #[test]
    fn normalizes_urls_and_rejects_unsafe_schemes() {
        assert_eq!(normalize_url("").unwrap(), "");
        assert_eq!(
            normalize_url("https://github.com").unwrap(),
            "https://github.com"
        );
        assert_eq!(
            normalize_url("jira.company.com/browse/AB-1").unwrap(),
            "https://jira.company.com/browse/AB-1"
        );
        assert!(normalize_url("javascript:alert(1)").is_err());
        assert!(normalize_url("file:///etc/passwd").is_err());
        assert!(normalize_url("just words").is_err());
    }
}
