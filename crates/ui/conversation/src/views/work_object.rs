//! Compact local "Work Object" cards for developer/product URLs inside messages
//! (GitHub PR/Issue/Commit/Repo, GitLab MR/Issue, Jira, Linear, Figma, Notion).
//!
//! Purely client-side URL parsing: zero network calls, zero third-party app setup.

use app_ui_kit::render::blocks::{Block, Inline};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::*;

use super::widgets::icon;
use crate::theme;

const MAX_OBJECTS_PER_MESSAGE: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkObject {
    pub service: &'static str,
    pub label: String,
    pub detail: String,
    pub url: String,
    pub color_hex: u32,
}

fn collect_inline_urls(inline: &Inline, out: &mut Vec<String>) {
    for segment in &inline.segments {
        if let Some(link) = segment.link.as_deref()
            && (link.starts_with("https://") || link.starts_with("http://"))
            && !out.iter().any(|known| known == link)
        {
            out.push(link.to_owned());
        }
    }
    for token in inline.text.split_whitespace() {
        let trimmed = token.trim_end_matches(['.', ',', ';', ':', ')', ']', '>', '!', '?']);
        if (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
            && !out.iter().any(|known| known == trimmed)
        {
            out.push(trimmed.to_owned());
        }
    }
}

pub fn extract_urls(blocks: &[Block]) -> Vec<String> {
    let mut urls = Vec::new();
    for block in blocks {
        match block {
            Block::Paragraph(inline) => collect_inline_urls(inline, &mut urls),
            Block::Heading { inline, .. } => collect_inline_urls(inline, &mut urls),
            Block::Quote(children) | Block::Reply { children, .. } => {
                for url in extract_urls(children) {
                    if !urls.iter().any(|known| known == &url) {
                        urls.push(url);
                    }
                }
            }
            _ => {}
        }
    }
    urls
}

fn split_host_and_path(url: &str) -> Option<(&str, &str)> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let rest = rest.split(['#', '?']).next().unwrap_or(rest);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.split(':').next().unwrap_or(host);
    Some((host, path.trim_matches('/')))
}

fn is_ticket_key(part: &str) -> bool {
    let Some((prefix, num)) = part.split_once('-') else {
        return false;
    };
    prefix.len() >= 2
        && prefix.len() <= 10
        && prefix
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && prefix
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
        && !num.is_empty()
        && num.chars().all(|c| c.is_ascii_digit())
}

pub fn parse_work_object(url: &str) -> Option<WorkObject> {
    let (host, path) = split_host_and_path(url)?;
    let host_lower = host.to_ascii_lowercase();
    let parts: Vec<&str> = if path.is_empty() {
        Vec::new()
    } else {
        path.split('/').filter(|p| !p.is_empty()).collect()
    };

    // GitHub
    if host_lower == "github.com" || host_lower == "www.github.com" {
        if parts.len() >= 4 && parts[2] == "pull" && parts[3].chars().all(|c| c.is_ascii_digit()) {
            return Some(WorkObject {
                service: "GitHub",
                label: format!("PR #{}", parts[3]),
                detail: format!("{}/{}", parts[0], parts[1]),
                url: url.to_owned(),
                color_hex: 0x2da44e,
            });
        }
        if parts.len() >= 4 && parts[2] == "issues" && parts[3].chars().all(|c| c.is_ascii_digit())
        {
            return Some(WorkObject {
                service: "GitHub",
                label: format!("Issue #{}", parts[3]),
                detail: format!("{}/{}", parts[0], parts[1]),
                url: url.to_owned(),
                color_hex: 0x8250df,
            });
        }
        if parts.len() >= 4 && parts[2] == "commit" && parts[3].len() >= 7 {
            let short: String = parts[3].chars().take(7).collect();
            return Some(WorkObject {
                service: "GitHub",
                label: format!("Commit {short}"),
                detail: format!("{}/{}", parts[0], parts[1]),
                url: url.to_owned(),
                color_hex: 0x57606a,
            });
        }
        if parts.len() == 2 {
            return Some(WorkObject {
                service: "GitHub",
                label: format!("{}/{}", parts[0], parts[1]),
                detail: "Repository".to_owned(),
                url: url.to_owned(),
                color_hex: 0x24292f,
            });
        }
    }

    // GitLab
    if host_lower == "gitlab.com" || host_lower.starts_with("gitlab.") {
        if let Some(pos) = parts.iter().position(|&p| p == "merge_requests")
            && let Some(id) = parts.get(pos + 1)
            && id.chars().all(|c| c.is_ascii_digit())
        {
            let repo = parts[..pos]
                .iter()
                .copied()
                .filter(|p| *p != "-")
                .collect::<Vec<_>>()
                .join("/");
            return Some(WorkObject {
                service: "GitLab",
                label: format!("MR !{id}"),
                detail: repo,
                url: url.to_owned(),
                color_hex: 0xe24329,
            });
        }
        if let Some(pos) = parts.iter().position(|&p| p == "issues")
            && let Some(id) = parts.get(pos + 1)
            && id.chars().all(|c| c.is_ascii_digit())
        {
            let repo = parts[..pos]
                .iter()
                .copied()
                .filter(|p| *p != "-")
                .collect::<Vec<_>>()
                .join("/");
            return Some(WorkObject {
                service: "GitLab",
                label: format!("Issue #{id}"),
                detail: repo,
                url: url.to_owned(),
                color_hex: 0xe24329,
            });
        }
    }

    // Linear
    if host_lower == "linear.app"
        && let Some(issue_pos) = parts.iter().position(|&p| p == "issue")
        && let Some(key) = parts.get(issue_pos + 1)
        && is_ticket_key(key)
    {
        return Some(WorkObject {
            service: "Linear",
            label: (*key).to_owned(),
            detail: parts.first().copied().unwrap_or("Linear").to_owned(),
            url: url.to_owned(),
            color_hex: 0x5e6ad2,
        });
    }

    // Jira (Cloud or self-hosted `/browse/KEY-123`)
    if let Some(browse_pos) = parts.iter().position(|&p| p == "browse")
        && let Some(key) = parts.get(browse_pos + 1)
        && is_ticket_key(key)
    {
        return Some(WorkObject {
            service: "Jira",
            label: (*key).to_owned(),
            detail: host.to_owned(),
            url: url.to_owned(),
            color_hex: 0x0052cc,
        });
    }

    // Figma
    if (host_lower == "figma.com" || host_lower == "www.figma.com")
        && let Some(kind) = parts.first()
        && matches!(*kind, "design" | "file" | "board" | "proto")
    {
        let label = parts
            .get(2)
            .map(|slug| slug.replace('-', " "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Design".to_owned());
        return Some(WorkObject {
            service: "Figma",
            label,
            detail: format!("Figma · {kind}"),
            url: url.to_owned(),
            color_hex: 0xa259ff,
        });
    }

    // Notion
    if host_lower.ends_with("notion.so") || host_lower.ends_with("notion.site") {
        let slug = parts.last().copied().unwrap_or("Page");
        let clean = slug.split('-').collect::<Vec<_>>();
        let label = if clean.len() > 1 && clean.last().is_some_and(|tail| tail.len() >= 20) {
            clean[..clean.len() - 1].join(" ")
        } else {
            slug.replace('-', " ")
        };
        return Some(WorkObject {
            service: "Notion",
            label: if label.trim().is_empty() {
                "Pagina".to_owned()
            } else {
                label
            },
            detail: "Notion".to_owned(),
            url: url.to_owned(),
            color_hex: 0x37352f,
        });
    }

    None
}

pub fn render_work_objects(blocks: &[Block], id_prefix: &str) -> Option<AnyElement> {
    let objects: Vec<WorkObject> = extract_urls(blocks)
        .into_iter()
        .filter_map(|url| parse_work_object(&url))
        .take(MAX_OBJECTS_PER_MESSAGE)
        .collect();
    if objects.is_empty() {
        return None;
    }
    let mut row = h_flex().flex_wrap().gap(px(6.)).mt(px(4.));
    for (idx, obj) in objects.into_iter().enumerate() {
        let open_url = obj.url.clone();
        let tooltip_url = obj.url.clone();
        let dot_color = rgb(obj.color_hex);
        let card = h_flex()
            .id(ElementId::Name(format!("{id_prefix}-wo-{idx}").into()))
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .items_center()
            .rounded(px(9.))
            .bg(theme::surface_raised())
            .border_1()
            .border_color(theme::border())
            .cursor_pointer()
            .hover(|card| card.bg(theme::row_hover()))
            .tooltip(move |window, cx| Tooltip::new(tooltip_url.clone()).build(window, cx))
            .on_click(move |_, _, cx| {
                app_base::open_link::open_url(cx, &open_url);
            })
            .child(div().size(px(8.)).rounded_full().flex_none().bg(dot_color))
            .child(
                v_flex()
                    .gap(px(1.))
                    .child(
                        div()
                            .max_w(px(220.))
                            .truncate()
                            .text_size(theme::text_small())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child(obj.label),
                    )
                    .child(
                        div()
                            .max_w(px(220.))
                            .truncate()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child(format!("{} · {}", obj.service, obj.detail)),
                    ),
            )
            .child(icon(IconName::ExternalLink, 12., theme::text_muted()));
        row = row.child(card);
    }
    Some(row.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::parse_work_object;

    #[test]
    fn recognizes_github_gitlab_jira_linear_figma_and_notion() {
        let pr = parse_work_object("https://github.com/fcaramella/blabla-teams/pull/42").unwrap();
        assert_eq!(pr.service, "GitHub");
        assert_eq!(pr.label, "PR #42");
        assert_eq!(pr.detail, "fcaramella/blabla-teams");

        let issue = parse_work_object("https://github.com/org/repo/issues/7").unwrap();
        assert_eq!(issue.label, "Issue #7");

        let mr = parse_work_object("https://gitlab.com/team/app/-/merge_requests/19").unwrap();
        assert_eq!(mr.service, "GitLab");
        assert_eq!(mr.label, "MR !19");
        assert_eq!(mr.detail, "team/app");

        let jira = parse_work_object("https://company.atlassian.net/browse/PROJ-123").unwrap();
        assert_eq!(jira.service, "Jira");
        assert_eq!(jira.label, "PROJ-123");

        let linear = parse_work_object("https://linear.app/acme/issue/ENG-88/fix-crash").unwrap();
        assert_eq!(linear.service, "Linear");
        assert_eq!(linear.label, "ENG-88");

        let figma =
            parse_work_object("https://www.figma.com/design/abc123/Landing-Redesign").unwrap();
        assert_eq!(figma.service, "Figma");
        assert_eq!(figma.label, "Landing Redesign");

        let notion =
            parse_work_object("https://www.notion.so/team/Release-Notes-0123456789abcdef0123")
                .unwrap();
        assert_eq!(notion.service, "Notion");
        assert_eq!(notion.label, "Release Notes");

        assert!(parse_work_object("https://example.com/hello").is_none());
    }
}
