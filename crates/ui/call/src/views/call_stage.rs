use std::sync::Arc;
use std::time::Instant;

use calling::{
    ControlRole, ControlState, RemoteInputEvent, RemoteKeyboardEvent, RemoteMouseButton,
    RemoteMouseEvent, RemoteMouseKind, VideoKey, gpui_key_to_vk,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::tr;
use crate::window_corners::WindowCorners as _;

use gpui_kit::component::tooltip::Tooltip;

use super::widgets::icon;
use crate::app_state::AppState;
use crate::call::{ShareStage, ZoomStep};
use crate::theme;

const STAGE_RADIUS: f32 = 12.;
const LABEL_OFFSET: f32 = 14.;
const STAGE_BACKGROUND: f32 = 0.04;
const LABEL_BACKGROUND: f32 = 0.6;
const LINE_HEIGHT: f32 = 20.;
const CHIP_HEIGHT: f32 = 30.;
const SHARE_FRAME_SELECTOR: &str = "call-stage-share-frame";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageMode {
    Docked,
    Fullscreen,
    PopOut,
}

fn stage_black() -> Hsla {
    hsla(0., 0., STAGE_BACKGROUND, 1.)
}

fn fitted_picture_size(stage_size: (f32, f32), image_size: (f32, f32)) -> (f32, f32) {
    crate::call::contain_size(stage_size, image_size)
}

pub(crate) fn stage_point_to_normalized(
    point: (f32, f32),
    bounds: (f32, f32, f32, f32),
    image_size: (f32, f32),
    zoom: f32,
    offset: (f32, f32),
) -> Option<(u16, u16)> {
    let (bx, by, bw, bh) = bounds;
    if bw <= 0.0 || bh <= 0.0 || image_size.0 <= 0.0 || image_size.1 <= 0.0 {
        return None;
    }
    let fitted = fitted_picture_size((bw, bh), image_size);
    let draw_w = fitted.0 * zoom;
    let draw_h = fitted.1 * zoom;
    if draw_w <= 0.0 || draw_h <= 0.0 {
        return None;
    }
    let container_w = bw * zoom;
    let container_h = bh * zoom;
    let img_left = bx + offset.0 + (container_w - draw_w) * 0.5;
    let img_top = by + offset.1 + (container_h - draw_h) * 0.5;
    let rx = (point.0 - img_left) / draw_w;
    let ry = (point.1 - img_top) / draw_h;
    const EDGE_EPS: f32 = 1e-4;
    if !(-EDGE_EPS..=1.0 + EDGE_EPS).contains(&rx) || !(-EDGE_EPS..=1.0 + EDGE_EPS).contains(&ry) {
        return None;
    }
    Some((
        (rx.clamp(0.0, 1.0) * 65535.0).round() as u16,
        (ry.clamp(0.0, 1.0) * 65535.0).round() as u16,
    ))
}

fn mouse_button_to_remote(button: MouseButton) -> Option<RemoteMouseButton> {
    match button {
        MouseButton::Left => Some(RemoteMouseButton::Left),
        MouseButton::Right => Some(RemoteMouseButton::Right),
        MouseButton::Middle => Some(RemoteMouseButton::Middle),
        _ => None,
    }
}

fn label_chip(text: String) -> Div {
    h_flex()
        .absolute()
        .top(px(LABEL_OFFSET))
        .left(px(LABEL_OFFSET))
        .h(px(30.))
        .px(px(12.))
        .gap(px(8.))
        .items_center()
        .rounded_full()
        .bg(hsla(0., 0., 0., LABEL_BACKGROUND))
        .text_color(theme::white())
        .text_size(theme::text_label())
        .font_weight(FontWeight::SEMIBOLD)
        .child(icon(IconName::ScreenShare, 15., theme::white()))
        .child(text)
}

fn picture(image: Option<Arc<RenderImage>>, stage: &ShareStage) -> AnyElement {
    let Some(image) = image else {
        return div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(theme::text_body())
            .text_color(theme::text_muted())
            .child(tr("calls.stage.waiting"))
            .into_any_element();
    };
    let size = stage.size();
    let pixels = image.size(0);
    let image_size = fitted_picture_size(size, (pixels.width.0 as f32, pixels.height.0 as f32));
    let (offset_x, offset_y) = stage.view.offset(size);
    let zoom = stage.view.zoom();
    div()
        .absolute()
        .left(px(offset_x))
        .top(px(offset_y))
        .w(relative(zoom))
        .h(relative(zoom))
        .flex()
        .items_center()
        .justify_center()
        .child(
            img(ImageSource::Render(image))
                .id(SHARE_FRAME_SELECTOR)
                .debug_selector(|| SHARE_FRAME_SELECTOR.into())
                .w(px(image_size.0 * zoom))
                .h(px(image_size.1 * zoom))
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

pub(super) fn share_stage_size_changed(
    previous: Option<(f32, f32)>,
    current: Option<(f32, f32)>,
) -> bool {
    match (previous, current) {
        (Some(previous), Some(current)) => {
            (previous.0 - current.0).abs() > 1. || (previous.1 - current.1).abs() > 1.
        }
        (None, Some((width, height))) => width > 1. && height > 1.,
        (Some(_), None) => true,
        (None, None) => false,
    }
}

fn measure(stage: &ShareStage) -> impl IntoElement {
    let bounds = stage.bounds.clone();
    canvas(
        |_, _, _| {},
        move |area, _, window, _| {
            let measured = (
                f32::from(area.origin.x),
                f32::from(area.origin.y),
                f32::from(area.size.width),
                f32::from(area.size.height),
            );
            if bounds.get() != measured {
                bounds.set(measured);
                window.refresh();
            }
        },
    )
    .absolute()
    .size_full()
}

fn zoom_chip(app: &Entity<AppState>, stage: &ShareStage) -> Option<AnyElement> {
    if !stage.view.is_zoomed() {
        return None;
    }
    let app = app.clone();
    Some(
        h_flex()
            .id("call-stage-zoom")
            .debug_selector(|| "shell/islands/main/call-stage/share-content/zoom-chip".into())
            .h(px(CHIP_HEIGHT))
            .px(px(12.))
            .gap(px(8.))
            .items_center()
            .rounded_full()
            .bg(hsla(0., 0., 0., LABEL_BACKGROUND))
            .text_color(theme::white())
            .text_size(theme::text_label())
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|chip| chip.opacity(0.85))
            .tooltip(|window, cx| Tooltip::new(tr("calls.stage.reset_zoom")).build(window, cx))
            .child(icon(IconName::Search, 15., theme::white()))
            .child(format!("{}%", stage.view.percent()))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                app.update(cx, |state, cx| state.zoom_share(ZoomStep::Reset, cx));
            })
            .into_any_element(),
    )
}

fn control_chip(app: &Entity<AppState>, rc: &calling::RemoteControlSnapshot) -> Option<AnyElement> {
    if rc.role != ControlRole::Viewer {
        return None;
    }
    match rc.state {
        ControlState::None if rc.sharer_capable => {
            let app = app.clone();
            Some(
                h_flex()
                    .id("call-stage-request-control")
                    .h(px(CHIP_HEIGHT))
                    .px(px(12.))
                    .gap(px(6.))
                    .items_center()
                    .rounded_full()
                    .bg(hsla(0., 0., 0., LABEL_BACKGROUND))
                    .text_color(theme::white())
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|chip| chip.opacity(0.85))
                    .child(tr("calls.remote_control.request"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        app.update(cx, |state, cx| state.request_call_control(cx));
                    })
                    .into_any_element(),
            )
        }
        ControlState::RequestSent => {
            let app = app.clone();
            Some(
                h_flex()
                    .id("call-stage-control-pending")
                    .h(px(CHIP_HEIGHT))
                    .px(px(12.))
                    .gap(px(8.))
                    .items_center()
                    .rounded_full()
                    .bg(theme::accent())
                    .text_color(theme::on_accent())
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("calls.remote_control.request_sent"))
                    .child(
                        div()
                            .id("call-stage-cancel-control")
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(theme::on_accent().opacity(0.2))
                            .cursor_pointer()
                            .hover(|b| b.opacity(0.85))
                            .child(tr("calls.remote_control.cancel"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                app.update(cx, |state, cx| state.cancel_call_control_request(cx));
                            }),
                    )
                    .into_any_element(),
            )
        }
        ControlState::LocalControlling => {
            let app = app.clone();
            Some(
                h_flex()
                    .id("call-stage-control-active")
                    .h(px(CHIP_HEIGHT))
                    .px(px(12.))
                    .gap(px(8.))
                    .items_center()
                    .rounded_full()
                    .bg(theme::red())
                    .text_color(theme::white())
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("calls.remote_control.active_controlling"))
                    .child(
                        div()
                            .id("call-stage-stop-control")
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(theme::white().opacity(0.2))
                            .cursor_pointer()
                            .hover(|b| b.opacity(0.85))
                            .child(tr("calls.remote_control.stop"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                app.update(cx, |state, cx| state.stop_call_control(cx));
                            }),
                    )
                    .into_any_element(),
            )
        }
        _ => None,
    }
}

pub fn popped_placeholder(app: &Entity<AppState>) -> AnyElement {
    let app = app.clone();
    v_flex()
        .id("call-stage-popped")
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .rounded(px(STAGE_RADIUS))
        .bg(stage_black())
        .text_size(theme::text_body())
        .text_color(theme::text_muted())
        .child(tr("calls.stage.popped"))
        .child(
            h_flex()
                .id("call-stage-bring-back")
                .h(px(CHIP_HEIGHT))
                .px(px(14.))
                .items_center()
                .rounded_full()
                .bg(theme::accent())
                .text_color(theme::on_accent())
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(|button| button.opacity(0.9))
                .child(tr("calls.stage.bring_back"))
                .on_click(move |_, _, cx| {
                    app.update(cx, |state, cx| state.return_stage_from_pop_out(cx))
                }),
        )
        .into_any_element()
}

/// `corners` rounds a stage that fills its window (pop-out, fullscreen overlay) like the window.
pub fn render_stage(
    app: &Entity<AppState>,
    state: &AppState,
    mode: StageMode,
    corners: Corners<Pixels>,
) -> Option<AnyElement> {
    if mode == StageMode::Docked && state.stage_fullscreen() {
        return None;
    }
    let call = state.call.as_ref()?;
    let label = call.model.sharing_label()?;
    let image = call.pictures.live(&VideoKey::Screen, Instant::now());
    let share_stage = &call.share_stage;
    let rc = call.model.remote_control.clone();
    let controlling = rc.role == ControlRole::Viewer && rc.state == ControlState::LocalControlling;
    let image_dims = image
        .as_ref()
        .map(|img| {
            let s = img.size(0);
            (s.width.0 as f32, s.height.0 as f32)
        })
        .unwrap_or((0.0, 0.0));
    let stage_bounds = share_stage.bounds.get();
    let stage_zoom = share_stage.view.zoom();
    let stage_offset = share_stage.view.offset((stage_bounds.2, stage_bounds.3));
    let toggle_app = app.clone();
    let wheel_app = app.clone();
    let down_app = app.clone();
    let right_down_app = app.clone();
    let middle_down_app = app.clone();
    let move_app = app.clone();
    let up_app = app.clone();
    let right_up_app = app.clone();
    let middle_up_app = app.clone();
    let up_out_app = app.clone();
    let key_down_app = app.clone();
    let key_up_app = app.clone();
    let mod_app = app.clone();
    let stage_focus = state.call_stage_focus.clone();
    let focus_for_click = stage_focus.clone();
    let position = |point: Point<Pixels>| (f32::from(point.x), f32::from(point.y));
    let top_right_chips = {
        let zoom = zoom_chip(app, share_stage);
        let control = control_chip(app, &rc);
        if zoom.is_some() || control.is_some() {
            Some(
                h_flex()
                    .absolute()
                    .top(px(LABEL_OFFSET))
                    .right(px(LABEL_OFFSET))
                    .gap(px(8.))
                    .items_center()
                    .children(control)
                    .children(zoom)
                    .into_any_element(),
            )
        } else {
            None
        }
    };
    Some(
        div()
            .id(match mode {
                StageMode::Docked => "call-stage",
                StageMode::Fullscreen => "call-stage-full",
                StageMode::PopOut => "call-stage-pop-out-window",
            })
            .when_some(stage_focus.as_ref(), |stage, focus| {
                stage.track_focus(focus)
            })
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(stage_black())
            .when(controlling, |stage| {
                stage.border_2().border_color(theme::accent())
            })
            .when(mode == StageMode::Docked, |stage| {
                stage
                    .rounded(px(STAGE_RADIUS))
                    .debug_selector(|| "shell/islands/main/call-stage/share-content".into())
            })
            .when(mode != StageMode::Docked, |stage| stage.corners(corners))
            .map(|stage| {
                if controlling {
                    stage.cursor_default()
                } else if share_stage.view.is_zoomed() {
                    stage.cursor_grab()
                } else {
                    stage.cursor_pointer()
                }
            })
            .on_scroll_wheel(move |event, _, cx| {
                if event.modifiers.control {
                    let scroll = f32::from(event.delta.pixel_delta(px(LINE_HEIGHT)).y);
                    wheel_app.update(cx, |state, cx| {
                        state.zoom_share_wheel(scroll, position(event.position), cx)
                    });
                    cx.stop_propagation();
                } else if controlling
                    && let Some((x, y)) = stage_point_to_normalized(
                        position(event.position),
                        stage_bounds,
                        image_dims,
                        stage_zoom,
                        stage_offset,
                    )
                {
                    let dy = f32::from(event.delta.pixel_delta(px(LINE_HEIGHT)).y);
                    let wheel_delta = if dy > 0.0 {
                        120
                    } else if dy < 0.0 {
                        -120
                    } else {
                        0
                    };
                    if wheel_delta != 0 {
                        wheel_app.update(cx, |state, cx| {
                            state.send_remote_input(
                                RemoteInputEvent::Mouse(RemoteMouseEvent {
                                    kind: RemoteMouseKind::Wheel,
                                    button: RemoteMouseButton::Left,
                                    button_down: false,
                                    wheel_button_down: false,
                                    x,
                                    y,
                                    wheel_delta,
                                }),
                                cx,
                            )
                        });
                    }
                    cx.stop_propagation();
                }
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                if controlling {
                    if let Some(focus) = &focus_for_click {
                        window.focus(focus, cx);
                    }
                    if let Some((x, y)) = stage_point_to_normalized(
                        position(event.position),
                        stage_bounds,
                        image_dims,
                        stage_zoom,
                        stage_offset,
                    ) {
                        down_app.update(cx, |state, cx| {
                            state.send_remote_input(
                                RemoteInputEvent::Mouse(RemoteMouseEvent {
                                    kind: RemoteMouseKind::Button,
                                    button: RemoteMouseButton::Left,
                                    button_down: true,
                                    wheel_button_down: false,
                                    x,
                                    y,
                                    wheel_delta: 0,
                                }),
                                cx,
                            )
                        });
                    }
                    return;
                }
                down_app.update(cx, |state, cx| {
                    state.begin_share_pan(position(event.position), cx)
                });
            })
            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                if controlling
                    && let Some((x, y)) = stage_point_to_normalized(
                        position(event.position),
                        stage_bounds,
                        image_dims,
                        stage_zoom,
                        stage_offset,
                    )
                {
                    right_down_app.update(cx, |state, cx| {
                        state.send_remote_input(
                            RemoteInputEvent::Mouse(RemoteMouseEvent {
                                kind: RemoteMouseKind::Button,
                                button: RemoteMouseButton::Right,
                                button_down: true,
                                wheel_button_down: false,
                                x,
                                y,
                                wheel_delta: 0,
                            }),
                            cx,
                        )
                    });
                    cx.stop_propagation();
                }
            })
            .on_mouse_down(MouseButton::Middle, move |event, _, cx| {
                if controlling
                    && let Some((x, y)) = stage_point_to_normalized(
                        position(event.position),
                        stage_bounds,
                        image_dims,
                        stage_zoom,
                        stage_offset,
                    )
                {
                    middle_down_app.update(cx, |state, cx| {
                        state.send_remote_input(
                            RemoteInputEvent::Mouse(RemoteMouseEvent {
                                kind: RemoteMouseKind::Button,
                                button: RemoteMouseButton::Middle,
                                button_down: true,
                                wheel_button_down: false,
                                x,
                                y,
                                wheel_delta: 0,
                            }),
                            cx,
                        )
                    });
                    cx.stop_propagation();
                }
            })
            .on_mouse_move(move |event, _, cx| {
                if controlling {
                    if let Some((x, y)) = stage_point_to_normalized(
                        position(event.position),
                        stage_bounds,
                        image_dims,
                        stage_zoom,
                        stage_offset,
                    ) {
                        let button = event
                            .pressed_button
                            .and_then(mouse_button_to_remote)
                            .unwrap_or(RemoteMouseButton::Left);
                        move_app.update(cx, |state, cx| {
                            state.send_remote_input(
                                RemoteInputEvent::Mouse(RemoteMouseEvent {
                                    kind: RemoteMouseKind::Move,
                                    button,
                                    button_down: event.pressed_button.is_some(),
                                    wheel_button_down: false,
                                    x,
                                    y,
                                    wheel_delta: 0,
                                }),
                                cx,
                            )
                        });
                    }
                    return;
                }
                // A drag that crosses the share, such as the side panel
                // edge, does not pan it.
                if event.pressed_button == Some(MouseButton::Left) && !cx.has_active_drag() {
                    move_app.update(cx, |state, cx| {
                        state.pan_share_to(position(event.position), cx)
                    });
                }
            })
            .on_mouse_up(MouseButton::Left, move |event, _, cx| {
                if controlling {
                    if let Some((x, y)) = stage_point_to_normalized(
                        position(event.position),
                        stage_bounds,
                        image_dims,
                        stage_zoom,
                        stage_offset,
                    ) {
                        up_app.update(cx, |state, cx| {
                            state.send_remote_input(
                                RemoteInputEvent::Mouse(RemoteMouseEvent {
                                    kind: RemoteMouseKind::Button,
                                    button: RemoteMouseButton::Left,
                                    button_down: false,
                                    wheel_button_down: false,
                                    x,
                                    y,
                                    wheel_delta: 0,
                                }),
                                cx,
                            )
                        });
                    }
                    return;
                }
                up_app.update(cx, |state, cx| state.end_share_pan(cx));
            })
            .on_mouse_up(MouseButton::Right, move |event, _, cx| {
                if controlling
                    && let Some((x, y)) = stage_point_to_normalized(
                        position(event.position),
                        stage_bounds,
                        image_dims,
                        stage_zoom,
                        stage_offset,
                    )
                {
                    right_up_app.update(cx, |state, cx| {
                        state.send_remote_input(
                            RemoteInputEvent::Mouse(RemoteMouseEvent {
                                kind: RemoteMouseKind::Button,
                                button: RemoteMouseButton::Right,
                                button_down: false,
                                wheel_button_down: false,
                                x,
                                y,
                                wheel_delta: 0,
                            }),
                            cx,
                        )
                    });
                }
            })
            .on_mouse_up(MouseButton::Middle, move |event, _, cx| {
                if controlling
                    && let Some((x, y)) = stage_point_to_normalized(
                        position(event.position),
                        stage_bounds,
                        image_dims,
                        stage_zoom,
                        stage_offset,
                    )
                {
                    middle_up_app.update(cx, |state, cx| {
                        state.send_remote_input(
                            RemoteInputEvent::Mouse(RemoteMouseEvent {
                                kind: RemoteMouseKind::Button,
                                button: RemoteMouseButton::Middle,
                                button_down: false,
                                wheel_button_down: false,
                                x,
                                y,
                                wheel_delta: 0,
                            }),
                            cx,
                        )
                    });
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
                if !controlling {
                    up_out_app.update(cx, |state, cx| state.end_share_pan(cx));
                }
            })
            .on_key_down(move |event, _, cx| {
                if controlling && let Some(vk_code) = gpui_key_to_vk(&event.keystroke.key) {
                    key_down_app.update(cx, |state, cx| {
                        state.send_remote_input(
                            RemoteInputEvent::Keyboard(RemoteKeyboardEvent {
                                code_type: 1,
                                vk_code,
                                key_up: false,
                                repeat: event.is_held,
                            }),
                            cx,
                        )
                    });
                    cx.stop_propagation();
                }
            })
            .on_key_up(move |event, _, cx| {
                if controlling && let Some(vk_code) = gpui_key_to_vk(&event.keystroke.key) {
                    key_up_app.update(cx, |state, cx| {
                        state.send_remote_input(
                            RemoteInputEvent::Keyboard(RemoteKeyboardEvent {
                                code_type: 1,
                                vk_code,
                                key_up: true,
                                repeat: false,
                            }),
                            cx,
                        )
                    });
                    cx.stop_propagation();
                }
            })
            .on_modifiers_changed(move |event, _, cx| {
                if controlling {
                    mod_app.update(cx, |state, cx| {
                        state.sync_remote_modifiers(event.modifiers, cx)
                    });
                }
            })
            .on_click(move |event, _, cx| {
                if !controlling && mode != StageMode::PopOut && event.click_count() >= 2 {
                    toggle_app.update(cx, |state, cx| state.toggle_stage_fullscreen(cx));
                }
            })
            .child(measure(share_stage))
            .child(picture(image, share_stage))
            .child(label_chip(label))
            .children(top_right_chips)
            .when(mode == StageMode::Fullscreen, |stage| {
                stage.child(
                    div()
                        .absolute()
                        .bottom(px(LABEL_OFFSET))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px(px(12.))
                                .py(px(6.))
                                .rounded_full()
                                .bg(hsla(0., 0., 0., LABEL_BACKGROUND))
                                .text_size(theme::text_small())
                                .text_color(theme::white())
                                .child(tr("calls.stage.full_window_hint")),
                        ),
                )
            })
            .into_any_element(),
    )
}

pub fn render_stage_overlay(
    app: &Entity<AppState>,
    state: &AppState,
    corners: Corners<Pixels>,
) -> Option<AnyElement> {
    if !state.stage_fullscreen()
        || state
            .call
            .as_ref()
            .is_some_and(|call| call.share_stage.popped)
    {
        return None;
    }
    let stage = render_stage(app, state, StageMode::Fullscreen, corners)?;
    Some(
        v_flex()
            .id("call-stage-overlay")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(stage_black())
            .corners(corners)
            .child(stage)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{fitted_picture_size, share_stage_size_changed};

    #[test]
    fn fitted_picture_uses_measured_stage_size_for_wide_and_tall_frames() {
        let wide_stage = (3380., 973.);
        let wide_frame = fitted_picture_size(wide_stage, (1280., 720.));
        assert!((wide_frame.1 - wide_stage.1).abs() < 0.01);
        assert!((wide_frame.0 / wide_frame.1 - 1280. / 720.).abs() < 0.001);
        assert!(wide_frame.0 < wide_stage.0);

        let tall_frame = fitted_picture_size(wide_stage, (720., 1280.));
        assert!((tall_frame.1 - wide_stage.1).abs() < 0.01);
        assert!((tall_frame.0 / tall_frame.1 - 720. / 1280.).abs() < 0.001);
        assert!(tall_frame.0 < wide_stage.0);
    }

    #[test]
    fn stage_resize_detection_ignores_origin_and_small_rounding_changes() {
        assert!(!share_stage_size_changed(
            Some((800., 600.)),
            Some((800.5, 600.5)),
        ));
        assert!(share_stage_size_changed(
            Some((800., 600.)),
            Some((1200., 900.)),
        ));
    }

    #[test]
    fn normalizes_stage_points_inside_fitted_video_rect() {
        // 16:9 video in a 1000x1000 square stage => drawn size 1000x562.5 centered at y=218.75..781.25.
        let bounds = (0., 0., 1000., 1000.);
        let image = (1920., 1080.);
        assert_eq!(
            super::stage_point_to_normalized((500., 500.), bounds, image, 1.0, (0., 0.)),
            Some((32768, 32768))
        );
        // Inside top letterbox bar -> None.
        assert!(
            super::stage_point_to_normalized((500., 100.), bounds, image, 1.0, (0., 0.)).is_none()
        );
        // Top-left and bottom-right corners of the video.
        assert_eq!(
            super::stage_point_to_normalized((0., 218.75), bounds, image, 1.0, (0., 0.)),
            Some((0, 0))
        );
        assert_eq!(
            super::stage_point_to_normalized((1000., 781.25), bounds, image, 1.0, (0., 0.)),
            Some((65535, 65535))
        );
        // Zoomed 2x shifted by (-500, -500) centers the video at the same middle pixel.
        assert_eq!(
            super::stage_point_to_normalized((500., 500.), bounds, image, 2.0, (-500., -500.)),
            Some((32768, 32768))
        );
    }
}
