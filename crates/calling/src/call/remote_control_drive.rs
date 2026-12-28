use std::time::Instant;

use libwebrtc::data_channel::DataChannelState;

use super::setup::DriveState;
use super::{CallControl, CallUpdate, Timeline};
use crate::remote_control::{
    CONTROL_DATA_ID, ControlRole, PROTOCOL_DATA_ID, RemoteControlSnapshot, SessionOutput,
    encode_input, encode_protocol_envelope,
};

pub(super) fn data_channel_open(s: &DriveState) -> bool {
    s.current
        .data_channel
        .as_ref()
        .is_some_and(|dc| dc.state() == DataChannelState::Open)
}

pub(super) fn can_accept_as_sharer(_s: &DriveState) -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::remote_input::accessibility_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
fn enrich_snapshot(mut snapshot: RemoteControlSnapshot) -> RemoteControlSnapshot {
    #[cfg(target_os = "macos")]
    {
        snapshot.accessibility_missing =
            snapshot.role == ControlRole::Sharer && !crate::remote_input::accessibility_trusted();
    }
    snapshot
}

pub(super) fn apply_remote_control_outputs(
    s: &mut DriveState,
    outputs: Vec<SessionOutput>,
    control: &CallControl,
    timeline: &Timeline,
) {
    for output in outputs {
        match output {
            SessionOutput::SendProtocol {
                recipients,
                message,
            } => {
                let Some(dc) = s.current.data_channel.as_ref() else {
                    continue;
                };
                if dc.state() != DataChannelState::Open {
                    continue;
                }
                let own_source_id = s.remote_control.own_source_id().unwrap_or(0);
                let payload = encode_protocol_envelope(&message);
                for frame in
                    s.packetizer
                        .frame(PROTOCOL_DATA_ID, own_source_id, &recipients, &payload)
                {
                    if let Err(error) = dc.send(&frame, true) {
                        timeline.record("remote control send failed", error.to_string());
                    }
                }
            }
            SessionOutput::SendInput { recipients, event } => {
                let Some(dc) = s.current.data_channel.as_ref() else {
                    continue;
                };
                if dc.state() != DataChannelState::Open {
                    continue;
                }
                let own_source_id = s.remote_control.own_source_id().unwrap_or(0);
                let payload = encode_input(&event);
                for frame in
                    s.packetizer
                        .frame(CONTROL_DATA_ID, own_source_id, &recipients, &payload)
                {
                    let _ = dc.send(&frame, true);
                }
            }
            SessionOutput::InjectInput(event) => {
                s.remote_input.inject(&event);
            }
            SessionOutput::ReleaseRemoteModifiers => {
                s.remote_input.release_all_modifiers();
            }
            SessionOutput::SnapshotChanged(snapshot) => {
                let enriched = enrich_snapshot(snapshot);
                s.last_accessibility_missing = enriched.accessibility_missing;
                control.send(CallUpdate::RemoteControl(enriched));
            }
            SessionOutput::Notice(text) => {
                control.send(CallUpdate::Notice(text));
            }
        }
    }
}

pub(super) fn sync_remote_control(s: &mut DriveState, control: &CallControl, timeline: &Timeline) {
    let (role, sharer_source_id) = if s.local_video.share_live() {
        (ControlRole::Sharer, None)
    } else if let Some((sharer_mri, _)) = s.roster.screen_share(&s.own_mri) {
        (ControlRole::Viewer, s.roster.data_source_id_of(&sharer_mri))
    } else if s.remote_direct_share.is_some() {
        let src = s
            .peer_mri
            .as_deref()
            .and_then(|mri| s.roster.data_source_id_of(mri));
        (ControlRole::Viewer, src)
    } else {
        (ControlRole::None, None)
    };
    let own_source_id = s.roster.own_data_source_id(&s.own_mri);
    let open = data_channel_open(s);
    let outputs = s.remote_control.sync_context(
        own_source_id,
        role,
        sharer_source_id,
        &s.roster,
        open,
        Instant::now(),
    );
    apply_remote_control_outputs(s, outputs, control, timeline);
}

pub(super) fn stop_remote_control(s: &mut DriveState, control: &CallControl, timeline: &Timeline) {
    s.remote_input.stop();
    let outputs = s.remote_control.stop_control(Instant::now());
    apply_remote_control_outputs(s, outputs, control, timeline);
}

pub(super) fn tick_remote_control(s: &mut DriveState, control: &CallControl, timeline: &Timeline) {
    let outputs = s.remote_control.tick(Instant::now());
    apply_remote_control_outputs(s, outputs, control, timeline);
    if s.local_video.share_live() {
        let missing = !can_accept_as_sharer(s);
        #[cfg(not(target_os = "macos"))]
        let missing = {
            let _ = missing;
            false
        };
        if missing != s.last_accessibility_missing {
            s.last_accessibility_missing = missing;
            let snapshot = enrich_snapshot(s.remote_control.snapshot());
            control.send(CallUpdate::RemoteControl(snapshot));
        }
    } else {
        s.last_accessibility_missing = false;
    }
}
