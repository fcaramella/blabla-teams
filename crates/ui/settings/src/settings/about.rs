use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::i18n::tr;
use crate::views::settings_rows::{caption, control_row, text_button};
use crate::{format, updater};

const FORK_REPO_URL: &str = "https://github.com/fcaramella/blabla-teams";
const LANDING_SITE_URL: &str = "https://fcaramella.github.io/blabla-teams/";
const UPSTREAM_REPO_URL: &str = "https://github.com/danieldaeschle/rusty-teams";

fn link_row(id: &'static str, title_key: &str, detail_key: &str, url: &'static str) -> Div {
    control_row(
        tr(title_key),
        tr(detail_key),
        text_button(id, tr("common.open")).on_click(move |_, _, cx| {
            app_base::open_link::open_url(cx, url);
        }),
    )
}

pub fn render() -> Div {
    let build_id = updater::running_version();
    let copied = build_id.to_owned();
    v_flex()
        .w_full()
        .child(caption(app_base::app_name().to_uppercase()))
        .child(control_row(
            tr("settings.help.version"),
            format::short_version(build_id, app_base::version::running_release()),
            div(),
        ))
        .child(control_row(
            tr("settings.about.build"),
            build_id.to_owned(),
            text_button("settings-copy-build", tr("common.copy")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
            }),
        ))
        .child(link_row(
            "settings-about-repo",
            "settings.about.repo",
            "settings.about.repo_detail",
            FORK_REPO_URL,
        ))
        .child(link_row(
            "settings-about-site",
            "settings.about.site",
            "settings.about.site_detail",
            LANDING_SITE_URL,
        ))
        .child(link_row(
            "settings-about-upstream",
            "settings.about.upstream",
            "settings.about.upstream_detail",
            UPSTREAM_REPO_URL,
        ))
}
