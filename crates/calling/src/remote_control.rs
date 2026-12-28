use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::roster::Roster;

pub const PROTOCOL_DATA_ID: u8 = 1;
pub const CONTROL_DATA_ID: u8 = 2;

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub const ACK_TIMEOUT: Duration = Duration::from_secs(10);
pub const HANDSHAKE_RETRY_INTERVAL: Duration = Duration::from_secs(3);
pub const HANDSHAKE_MAX_RETRIES: u8 = 5;
pub const MAX_INPUT_EVENTS_PER_SEC: u32 = 200;

const INPUT_KIND_KEYBOARD: u8 = 0;
const INPUT_KIND_MOUSE: u8 = 1;
const KEY_CODE_TYPE_VK: u8 = 1;

const VK_SHIFT: u8 = 16;
const VK_CONTROL: u8 = 17;
const VK_MENU: u8 = 18;
const VK_LWIN: u8 = 91;

macro_rules! u8_enum_serde {
    ($name:ident { $($variant:ident = $value:expr),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
        #[repr(u8)]
        pub enum $name {
            #[default]
            $($variant = $value,)+
        }

        impl $name {
            pub fn from_u8(value: u8) -> Option<Self> {
                match value {
                    $($value => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_u8(*self as u8)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = u8::deserialize(deserializer)?;
                Self::from_u8(value).ok_or_else(|| {
                    serde::de::Error::custom(format!("invalid {} value: {value}", stringify!($name)))
                })
            }
        }
    };
}

u8_enum_serde!(ControlAction {
    Available = 0,
    ControlRequest = 1,
    CancelControlRequest = 2,
    AcceptRequest = 3,
    RejectRequest = 4,
    Ack = 5,
    GiveControl = 6,
    TerminateNoAck = 7,
    Terminate = 8,
    AvailableAck = 9,
    AvailableNack = 10,
    RenderedAtViewer = 11,
});

u8_enum_serde!(TerminatedReason {
    None = 0,
    SharerDenied = 1,
    SharerNoResponse = 2,
    SharerBusy = 3,
    AckTimeout = 4,
    SharerTerminated = 5,
    ViewerTerminated = 6,
    DataChannelError = 7,
    ViewerCancelled = 8,
    SharerControlDisabled = 9,
    UnknownSender = 10,
    MultipleSharers = 11,
});

u8_enum_serde!(ControlState {
    None = 0,
    RequestSent = 1,
    WaitingForControlAck = 2,
    RemoteControlling = 3,
    LocalControlling = 4,
    WaitingForTerminateAck = 5,
});

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ControlRole {
    #[default]
    None,
    Sharer,
    Viewer,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolMessage {
    pub action: ControlAction,
    #[serde(default)]
    pub terminated_reason: TerminatedReason,
    #[serde(default)]
    pub control_state: ControlState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handshake_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause_id: Option<String>,
}

#[derive(Serialize)]
struct OuterEnvelope<'a> {
    #[serde(rename = "type")]
    kind: u8,
    message: &'a str,
}

#[derive(Deserialize)]
struct OuterEnvelopeOwned {
    #[serde(rename = "type")]
    kind: u8,
    message: String,
}

pub fn encode_protocol_envelope(message: &ProtocolMessage) -> Vec<u8> {
    let inner = serde_json::to_string(message).unwrap_or_else(|_| "{}".to_owned());
    let outer = OuterEnvelope {
        kind: 0,
        message: &inner,
    };
    serde_json::to_vec(&outer).unwrap_or_default()
}

pub fn decode_protocol_envelope(payload: &[u8]) -> Option<ProtocolMessage> {
    let outer: OuterEnvelopeOwned = serde_json::from_slice(payload).ok()?;
    if outer.kind != 0 {
        return None;
    }
    serde_json::from_str(&outer.message).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RemoteMouseKind {
    Move = 0,
    Wheel = 1,
    Button = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RemoteMouseButton {
    Left = 0,
    Right = 1,
    Middle = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteMouseEvent {
    pub kind: RemoteMouseKind,
    pub button: RemoteMouseButton,
    pub button_down: bool,
    pub wheel_button_down: bool,
    pub x: u16,
    pub y: u16,
    pub wheel_delta: i8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteKeyboardEvent {
    pub code_type: u8,
    pub vk_code: u8,
    pub key_up: bool,
    pub repeat: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteInputEvent {
    Mouse(RemoteMouseEvent),
    Keyboard(RemoteKeyboardEvent),
}

pub fn encode_input(event: &RemoteInputEvent) -> Vec<u8> {
    match *event {
        RemoteInputEvent::Mouse(mouse) => {
            let flags = ((mouse.kind as u8) & 0x03)
                | (((mouse.button as u8) & 0x07) << 2)
                | ((mouse.button_down as u8) << 5)
                | ((mouse.wheel_button_down as u8) << 6);
            let [x_lo, x_hi] = mouse.x.to_le_bytes();
            let [y_lo, y_hi] = mouse.y.to_le_bytes();
            vec![
                INPUT_KIND_MOUSE,
                flags,
                x_lo,
                x_hi,
                y_lo,
                y_hi,
                mouse.wheel_delta as u8,
            ]
        }
        RemoteInputEvent::Keyboard(key) => {
            let flags =
                (key.code_type & 0x03) | ((key.key_up as u8) << 4) | ((key.repeat as u8) << 5);
            vec![INPUT_KIND_KEYBOARD, flags, key.vk_code]
        }
    }
}

pub fn decode_input(payload: &[u8]) -> Option<RemoteInputEvent> {
    let first = *payload.first()?;
    match first {
        INPUT_KIND_MOUSE => {
            if payload.len() < 7 {
                return None;
            }
            let flags = payload[1];
            let kind = match flags & 0x03 {
                0 => RemoteMouseKind::Move,
                1 => RemoteMouseKind::Wheel,
                2 => RemoteMouseKind::Button,
                _ => return None,
            };
            let button = match (flags >> 2) & 0x07 {
                0 => RemoteMouseButton::Left,
                1 => RemoteMouseButton::Right,
                2 => RemoteMouseButton::Middle,
                _ => return None,
            };
            let button_down = (flags >> 5) & 1 != 0;
            let wheel_button_down = (flags >> 6) & 1 != 0;
            let x = u16::from_le_bytes([payload[2], payload[3]]);
            let y = u16::from_le_bytes([payload[4], payload[5]]);
            let wheel_delta = payload[6] as i8;
            Some(RemoteInputEvent::Mouse(RemoteMouseEvent {
                kind,
                button,
                button_down,
                wheel_button_down,
                x,
                y,
                wheel_delta,
            }))
        }
        INPUT_KIND_KEYBOARD => {
            if payload.len() < 3 {
                return None;
            }
            let flags = payload[1];
            let code_type = flags & 0x03;
            let key_up = (flags >> 4) & 1 != 0;
            let repeat = (flags >> 5) & 1 != 0;
            Some(RemoteInputEvent::Keyboard(RemoteKeyboardEvent {
                code_type,
                vk_code: payload[2],
                key_up,
                repeat,
            }))
        }
        _ => None,
    }
}

pub fn modifier_release_events() -> [RemoteInputEvent; 4] {
    [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN].map(|vk_code| {
        RemoteInputEvent::Keyboard(RemoteKeyboardEvent {
            code_type: KEY_CODE_TYPE_VK,
            vk_code,
            key_up: true,
            repeat: false,
        })
    })
}

pub fn gpui_key_to_vk(key: &str) -> Option<u8> {
    let lower = key.to_ascii_lowercase();
    if lower.len() == 1 {
        let byte = lower.as_bytes()[0];
        if byte.is_ascii_lowercase() {
            return Some(byte.to_ascii_uppercase());
        }
        if byte.is_ascii_digit() {
            return Some(byte);
        }
        return match byte {
            b';' => Some(0xba),
            b'=' => Some(0xbb),
            b',' => Some(0xbc),
            b'-' => Some(0xbd),
            b'.' => Some(0xbe),
            b'/' => Some(0xbf),
            b'`' => Some(0xc0),
            b'[' => Some(0xdb),
            b'\\' => Some(0xdc),
            b']' => Some(0xdd),
            b'\'' => Some(0xde),
            b' ' => Some(0x20),
            _ => None,
        };
    }
    match lower.as_str() {
        "backspace" => Some(0x08),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0d),
        "shift" => Some(VK_SHIFT),
        "control" | "ctrl" => Some(VK_CONTROL),
        "alt" | "option" => Some(VK_MENU),
        "platform" | "super" | "cmd" | "command" | "meta" => Some(VK_LWIN),
        "capslock" => Some(0x14),
        "escape" | "esc" => Some(0x1b),
        "space" => Some(0x20),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "end" => Some(0x23),
        "home" => Some(0x24),
        "left" => Some(0x25),
        "up" => Some(0x26),
        "right" => Some(0x27),
        "down" => Some(0x28),
        "insert" => Some(0x2d),
        "delete" => Some(0x2e),
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7a),
        "f12" => Some(0x7b),
        _ => None,
    }
}

pub fn vk_to_macos_keycode(vk: u8) -> Option<u16> {
    match vk {
        b'A' => Some(0),
        b'S' => Some(1),
        b'D' => Some(2),
        b'F' => Some(3),
        b'H' => Some(4),
        b'G' => Some(5),
        b'Z' => Some(6),
        b'X' => Some(7),
        b'C' => Some(8),
        b'V' => Some(9),
        b'B' => Some(11),
        b'Q' => Some(12),
        b'W' => Some(13),
        b'E' => Some(14),
        b'R' => Some(15),
        b'Y' => Some(16),
        b'T' => Some(17),
        b'1' => Some(18),
        b'2' => Some(19),
        b'3' => Some(20),
        b'4' => Some(21),
        b'6' => Some(22),
        b'5' => Some(23),
        0xbb => Some(24), // =
        b'9' => Some(25),
        b'7' => Some(26),
        0xbd => Some(27), // -
        b'8' => Some(28),
        b'0' => Some(29),
        0xdd => Some(30), // ]
        b'O' => Some(31),
        b'U' => Some(32),
        0xdb => Some(33), // [
        b'I' => Some(34),
        b'P' => Some(35),
        0x0d => Some(36), // Return
        b'L' => Some(37),
        b'J' => Some(38),
        0xde => Some(39), // '
        b'K' => Some(40),
        0xba => Some(41), // ;
        0xdc => Some(42), // \
        0xbc => Some(43), // ,
        0xbf => Some(44), // /
        b'N' => Some(45),
        b'M' => Some(46),
        0xbe => Some(47),                     // .
        0x09 => Some(48),                     // Tab
        0x20 => Some(49),                     // Space
        0xc0 => Some(50),                     // `
        0x08 => Some(51),                     // Backspace (macOS Delete)
        0x1b => Some(53),                     // Escape
        VK_LWIN | 92 => Some(55),             // Command
        VK_SHIFT | 0xa0 | 0xa1 => Some(56),   // Shift
        0x14 => Some(57),                     // CapsLock
        VK_MENU | 0xa4 | 0xa5 => Some(58),    // Option / Alt
        VK_CONTROL | 0xa2 | 0xa3 => Some(59), // Control
        0x70 => Some(122),                    // F1
        0x71 => Some(120),                    // F2
        0x72 => Some(99),                     // F3
        0x73 => Some(118),                    // F4
        0x74 => Some(96),                     // F5
        0x75 => Some(97),                     // F6
        0x76 => Some(98),                     // F7
        0x77 => Some(100),                    // F8
        0x78 => Some(101),                    // F9
        0x79 => Some(109),                    // F10
        0x7a => Some(103),                    // F11
        0x7b => Some(111),                    // F12
        0x24 => Some(115),                    // Home
        0x21 => Some(116),                    // PageUp
        0x2e => Some(117),                    // ForwardDelete
        0x23 => Some(119),                    // End
        0x22 => Some(121),                    // PageDown
        0x25 => Some(123),                    // Left
        0x27 => Some(124),                    // Right
        0x28 => Some(125),                    // Down
        0x26 => Some(126),                    // Up
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteControlParticipant {
    pub mri: String,
    pub name: String,
    pub data_source_id: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteControlSnapshot {
    pub role: ControlRole,
    pub state: ControlState,
    pub sharer_capable: bool,
    pub controller_mri: Option<String>,
    pub controller_name: Option<String>,
    pub pending_requester_mri: Option<String>,
    pub pending_requester_name: Option<String>,
    pub capable_participants: Vec<RemoteControlParticipant>,
    pub accessibility_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionOutput {
    SendProtocol {
        recipients: Vec<u32>,
        message: ProtocolMessage,
    },
    SendInput {
        recipients: Vec<u32>,
        event: RemoteInputEvent,
    },
    InjectInput(RemoteInputEvent),
    ReleaseRemoteModifiers,
    SnapshotChanged(RemoteControlSnapshot),
    Notice(String),
}

struct PendingRequester {
    source_id: u32,
    mri: String,
    name: String,
    cause_id: String,
}

pub struct RemoteControlSession {
    role: ControlRole,
    state: ControlState,
    own_source_id: Option<u32>,
    sharer_source_id: Option<u32>,
    controller_source_id: Option<u32>,
    controller_mri: Option<String>,
    controller_name: Option<String>,
    pending_requester: Option<PendingRequester>,
    capable_viewers: BTreeMap<u32, RemoteControlParticipant>,
    sharer_capable: bool,
    handshake_id: Option<String>,
    handshake_retries: u8,
    handshake_next_at: Option<Instant>,
    request_deadline: Option<Instant>,
    ack_deadline: Option<Instant>,
    input_window_start: Instant,
    input_window_count: u32,
    last_snapshot: RemoteControlSnapshot,
    active_cause_id: Option<String>,
    terminate_peer: Option<u32>,
}

impl Default for RemoteControlSession {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteControlSession {
    pub fn new() -> Self {
        Self {
            role: ControlRole::None,
            state: ControlState::None,
            own_source_id: None,
            sharer_source_id: None,
            controller_source_id: None,
            controller_mri: None,
            controller_name: None,
            pending_requester: None,
            capable_viewers: BTreeMap::new(),
            sharer_capable: false,
            handshake_id: None,
            handshake_retries: 0,
            handshake_next_at: None,
            request_deadline: None,
            ack_deadline: None,
            input_window_start: Instant::now(),
            input_window_count: 0,
            last_snapshot: RemoteControlSnapshot::default(),
            active_cause_id: None,
            terminate_peer: None,
        }
    }

    pub fn role(&self) -> ControlRole {
        self.role
    }

    pub fn state(&self) -> ControlState {
        self.state
    }

    pub fn own_source_id(&self) -> Option<u32> {
        self.own_source_id
    }

    pub fn snapshot(&self) -> RemoteControlSnapshot {
        RemoteControlSnapshot {
            role: self.role,
            state: self.state,
            sharer_capable: self.sharer_capable,
            controller_mri: self.controller_mri.clone(),
            controller_name: self.controller_name.clone(),
            pending_requester_mri: self.pending_requester.as_ref().map(|p| p.mri.clone()),
            pending_requester_name: self.pending_requester.as_ref().map(|p| p.name.clone()),
            capable_participants: self.capable_viewers.values().cloned().collect(),
            accessibility_missing: false,
        }
    }

    fn emit_snapshot(&mut self, out: &mut Vec<SessionOutput>) {
        let snap = self.snapshot();
        if snap != self.last_snapshot {
            self.last_snapshot = snap.clone();
            out.push(SessionOutput::SnapshotChanged(snap));
        }
    }

    fn clear_active_control(&mut self, out: &mut Vec<SessionOutput>) {
        let was_remote = self.state == ControlState::RemoteControlling;
        self.controller_source_id = None;
        self.controller_mri = None;
        self.controller_name = None;
        self.active_cause_id = None;
        self.terminate_peer = None;
        self.request_deadline = None;
        self.ack_deadline = None;
        self.state = ControlState::None;
        if was_remote {
            out.push(SessionOutput::ReleaseRemoteModifiers);
        }
    }

    fn reset_role_state(&mut self, out: &mut Vec<SessionOutput>) {
        if let Some(peer) = self.controller_source_id.or(self.terminate_peer) {
            out.push(SessionOutput::SendProtocol {
                recipients: vec![peer],
                message: ProtocolMessage {
                    action: ControlAction::TerminateNoAck,
                    terminated_reason: if self.role == ControlRole::Sharer {
                        TerminatedReason::SharerTerminated
                    } else {
                        TerminatedReason::ViewerTerminated
                    },
                    control_state: ControlState::None,
                    handshake_id: None,
                    cause_id: self.active_cause_id.clone(),
                },
            });
        } else if self.role == ControlRole::Viewer
            && self.state == ControlState::LocalControlling
            && let Some(sharer) = self.sharer_source_id
        {
            for event in modifier_release_events() {
                out.push(SessionOutput::SendInput {
                    recipients: vec![sharer],
                    event,
                });
            }
            out.push(SessionOutput::SendProtocol {
                recipients: vec![sharer],
                message: ProtocolMessage {
                    action: ControlAction::TerminateNoAck,
                    terminated_reason: TerminatedReason::ViewerTerminated,
                    control_state: ControlState::None,
                    handshake_id: None,
                    cause_id: self.active_cause_id.clone(),
                },
            });
        }
        self.clear_active_control(out);
        self.pending_requester = None;
        self.capable_viewers.clear();
        self.sharer_capable = false;
        self.sharer_source_id = None;
        self.handshake_id = None;
        self.handshake_retries = 0;
        self.handshake_next_at = None;
    }

    pub fn sync_context(
        &mut self,
        own_source_id: Option<u32>,
        role: ControlRole,
        sharer_source_id: Option<u32>,
        roster: &Roster,
        data_channel_open: bool,
        now: Instant,
    ) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        self.own_source_id = own_source_id;

        if role != self.role
            || (role == ControlRole::Viewer && sharer_source_id != self.sharer_source_id)
        {
            self.reset_role_state(&mut out);
            self.role = role;
            self.sharer_source_id = sharer_source_id;
        }

        if role == ControlRole::Sharer {
            // Refresh names and prune viewers who left the call.
            self.capable_viewers.retain(|src, entry| {
                if let Some(member) = roster.member_by_data_source_id(*src) {
                    if !member.display_name.is_empty() {
                        entry.name = member.display_name.clone();
                    }
                    entry.mri = member.mri.clone();
                    true
                } else {
                    false
                }
            });
            if let Some(ctrl_src) = self.controller_source_id {
                if let Some(member) = roster.member_by_data_source_id(ctrl_src) {
                    if !member.display_name.is_empty() {
                        self.controller_name = Some(member.display_name.clone());
                    }
                } else {
                    self.clear_active_control(&mut out);
                    out.push(SessionOutput::Notice(
                        "Il partecipante con il controllo ha lasciato la chiamata.".to_owned(),
                    ));
                }
            }
            if let Some(pending) = &mut self.pending_requester {
                if let Some(member) = roster.member_by_data_source_id(pending.source_id) {
                    if !member.display_name.is_empty() {
                        pending.name = member.display_name.clone();
                    }
                } else {
                    self.pending_requester = None;
                }
            }
        } else if role == ControlRole::Viewer
            && data_channel_open
            && own_source_id.is_some()
            && let Some(target) = self.sharer_source_id
            && !self.sharer_capable
            && self.handshake_id.is_none()
        {
            let id = uuid::Uuid::new_v4().to_string();
            self.handshake_id = Some(id.clone());
            self.handshake_retries = 1;
            self.handshake_next_at = Some(now + HANDSHAKE_RETRY_INTERVAL);
            out.push(SessionOutput::SendProtocol {
                recipients: vec![target],
                message: ProtocolMessage {
                    action: ControlAction::Available,
                    terminated_reason: TerminatedReason::None,
                    control_state: ControlState::None,
                    handshake_id: Some(id),
                    cause_id: None,
                },
            });
        }

        self.emit_snapshot(&mut out);
        out
    }

    pub fn on_protocol(
        &mut self,
        sender_source_id: u32,
        payload: &[u8],
        roster: &Roster,
        can_accept_as_sharer: bool,
        now: Instant,
    ) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        let Some(msg) = decode_protocol_envelope(payload) else {
            return out;
        };

        match msg.action {
            ControlAction::Available if self.role == ControlRole::Sharer => {
                let (mri, name) = participant_info(roster, sender_source_id);
                if can_accept_as_sharer {
                    self.capable_viewers.insert(
                        sender_source_id,
                        RemoteControlParticipant {
                            mri,
                            name,
                            data_source_id: sender_source_id,
                        },
                    );
                    out.push(SessionOutput::SendProtocol {
                        recipients: vec![sender_source_id],
                        message: ProtocolMessage {
                            action: ControlAction::AvailableAck,
                            terminated_reason: TerminatedReason::None,
                            control_state: self.state,
                            handshake_id: msg.handshake_id,
                            cause_id: None,
                        },
                    });
                } else {
                    out.push(SessionOutput::SendProtocol {
                        recipients: vec![sender_source_id],
                        message: ProtocolMessage {
                            action: ControlAction::AvailableNack,
                            terminated_reason: TerminatedReason::SharerControlDisabled,
                            control_state: ControlState::None,
                            handshake_id: msg.handshake_id,
                            cause_id: None,
                        },
                    });
                }
            }
            ControlAction::AvailableAck
                if self.role == ControlRole::Viewer
                    && self.sharer_source_id == Some(sender_source_id) =>
            {
                self.sharer_capable = true;
                self.handshake_next_at = None;
            }
            ControlAction::AvailableNack
                if self.role == ControlRole::Viewer
                    && self.sharer_source_id == Some(sender_source_id) =>
            {
                self.sharer_capable = false;
                self.handshake_next_at = None;
            }
            ControlAction::ControlRequest if self.role == ControlRole::Sharer => {
                let (mri, name) = participant_info(roster, sender_source_id);
                if !can_accept_as_sharer {
                    out.push(SessionOutput::SendProtocol {
                        recipients: vec![sender_source_id],
                        message: ProtocolMessage {
                            action: ControlAction::RejectRequest,
                            terminated_reason: TerminatedReason::SharerControlDisabled,
                            control_state: ControlState::None,
                            handshake_id: None,
                            cause_id: msg.cause_id,
                        },
                    });
                } else if self.state != ControlState::None || self.pending_requester.is_some() {
                    out.push(SessionOutput::SendProtocol {
                        recipients: vec![sender_source_id],
                        message: ProtocolMessage {
                            action: ControlAction::RejectRequest,
                            terminated_reason: TerminatedReason::SharerBusy,
                            control_state: self.state,
                            handshake_id: None,
                            cause_id: msg.cause_id,
                        },
                    });
                } else {
                    self.capable_viewers
                        .entry(sender_source_id)
                        .or_insert_with(|| RemoteControlParticipant {
                            mri: mri.clone(),
                            name: name.clone(),
                            data_source_id: sender_source_id,
                        });
                    self.pending_requester = Some(PendingRequester {
                        source_id: sender_source_id,
                        mri,
                        name,
                        cause_id: msg
                            .cause_id
                            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                    });
                    self.request_deadline = Some(now + REQUEST_TIMEOUT);
                }
            }
            ControlAction::CancelControlRequest if self.role == ControlRole::Sharer => {
                if self
                    .pending_requester
                    .as_ref()
                    .is_some_and(|p| p.source_id == sender_source_id)
                {
                    self.pending_requester = None;
                    self.request_deadline = None;
                }
            }
            ControlAction::AcceptRequest
                if self.role == ControlRole::Viewer
                    && self.state == ControlState::RequestSent
                    && self.sharer_source_id == Some(sender_source_id) =>
            {
                self.state = ControlState::LocalControlling;
                self.request_deadline = None;
                self.sharer_capable = true;
                self.active_cause_id = msg.cause_id.clone();
                out.push(SessionOutput::SendProtocol {
                    recipients: vec![sender_source_id],
                    message: ProtocolMessage {
                        action: ControlAction::Ack,
                        terminated_reason: TerminatedReason::None,
                        control_state: ControlState::LocalControlling,
                        handshake_id: None,
                        cause_id: msg.cause_id,
                    },
                });
            }
            ControlAction::RejectRequest
                if self.role == ControlRole::Viewer
                    && self.state == ControlState::RequestSent
                    && self.sharer_source_id == Some(sender_source_id) =>
            {
                self.clear_active_control(&mut out);
                let text = match msg.terminated_reason {
                    TerminatedReason::SharerBusy => {
                        "Il presentatore sta già condividendo il controllo con un altro partecipante."
                    }
                    TerminatedReason::SharerNoResponse => {
                        "Nessuna risposta alla richiesta di controllo."
                    }
                    TerminatedReason::SharerControlDisabled => {
                        "Il presentatore non consente il controllo remoto."
                    }
                    _ => "Richiesta di controllo rifiutata.",
                };
                out.push(SessionOutput::Notice(text.to_owned()));
            }
            ControlAction::GiveControl
                if self.role == ControlRole::Viewer
                    && self.sharer_source_id == Some(sender_source_id) =>
            {
                self.state = ControlState::LocalControlling;
                self.sharer_capable = true;
                self.request_deadline = None;
                self.ack_deadline = None;
                self.active_cause_id = msg.cause_id.clone();
                out.push(SessionOutput::SendProtocol {
                    recipients: vec![sender_source_id],
                    message: ProtocolMessage {
                        action: ControlAction::Ack,
                        terminated_reason: TerminatedReason::None,
                        control_state: ControlState::LocalControlling,
                        handshake_id: None,
                        cause_id: msg.cause_id,
                    },
                });
                out.push(SessionOutput::Notice(
                    "Ti è stato concesso il controllo dello schermo.".to_owned(),
                ));
            }
            ControlAction::Ack => {
                if self.role == ControlRole::Sharer
                    && self.state == ControlState::WaitingForControlAck
                    && self.controller_source_id == Some(sender_source_id)
                {
                    self.state = ControlState::RemoteControlling;
                    self.ack_deadline = None;
                } else if self.state == ControlState::WaitingForTerminateAck
                    && self.terminate_peer == Some(sender_source_id)
                {
                    self.clear_active_control(&mut out);
                }
            }
            ControlAction::Terminate => {
                let matches_active = match self.role {
                    ControlRole::Sharer => {
                        self.controller_source_id == Some(sender_source_id)
                            || self.terminate_peer == Some(sender_source_id)
                    }
                    ControlRole::Viewer => self.sharer_source_id == Some(sender_source_id),
                    ControlRole::None => false,
                };
                if matches_active {
                    self.clear_active_control(&mut out);
                    out.push(SessionOutput::SendProtocol {
                        recipients: vec![sender_source_id],
                        message: ProtocolMessage {
                            action: ControlAction::Ack,
                            terminated_reason: TerminatedReason::None,
                            control_state: ControlState::None,
                            handshake_id: None,
                            cause_id: msg.cause_id,
                        },
                    });
                    out.push(SessionOutput::Notice(
                        "Il controllo dello schermo è terminato.".to_owned(),
                    ));
                }
            }
            ControlAction::TerminateNoAck => {
                let matches_active = match self.role {
                    ControlRole::Sharer => {
                        self.controller_source_id == Some(sender_source_id)
                            || self.terminate_peer == Some(sender_source_id)
                    }
                    ControlRole::Viewer => self.sharer_source_id == Some(sender_source_id),
                    ControlRole::None => false,
                };
                if matches_active {
                    self.clear_active_control(&mut out);
                    out.push(SessionOutput::Notice(
                        "Il controllo dello schermo è terminato.".to_owned(),
                    ));
                }
            }
            _ => {}
        }

        self.emit_snapshot(&mut out);
        out
    }

    pub fn on_control_input(
        &mut self,
        sender_source_id: u32,
        payload: &[u8],
        now: Instant,
    ) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        // Mandatory security invariant: only accept input from the single authorized controller
        // while actively in RemoteControlling as Sharer.
        if self.role != ControlRole::Sharer
            || self.state != ControlState::RemoteControlling
            || self.controller_source_id != Some(sender_source_id)
        {
            return out;
        }
        if now.duration_since(self.input_window_start) >= Duration::from_secs(1) {
            self.input_window_start = now;
            self.input_window_count = 0;
        }
        if self.input_window_count >= MAX_INPUT_EVENTS_PER_SEC {
            return out;
        }
        if let Some(event) = decode_input(payload) {
            self.input_window_count += 1;
            out.push(SessionOutput::InjectInput(event));
        }
        out
    }

    pub fn request_control(&mut self, now: Instant) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        if self.role != ControlRole::Viewer || self.state != ControlState::None {
            return out;
        }
        let Some(sharer) = self.sharer_source_id else {
            return out;
        };
        let cause_id = uuid::Uuid::new_v4().to_string();
        self.active_cause_id = Some(cause_id.clone());
        self.state = ControlState::RequestSent;
        self.request_deadline = Some(now + REQUEST_TIMEOUT);
        out.push(SessionOutput::SendProtocol {
            recipients: vec![sharer],
            message: ProtocolMessage {
                action: ControlAction::ControlRequest,
                terminated_reason: TerminatedReason::None,
                control_state: ControlState::RequestSent,
                handshake_id: None,
                cause_id: Some(cause_id),
            },
        });
        self.emit_snapshot(&mut out);
        out
    }

    pub fn cancel_request(&mut self) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        if self.role != ControlRole::Viewer || self.state != ControlState::RequestSent {
            return out;
        }
        if let Some(sharer) = self.sharer_source_id {
            out.push(SessionOutput::SendProtocol {
                recipients: vec![sharer],
                message: ProtocolMessage {
                    action: ControlAction::CancelControlRequest,
                    terminated_reason: TerminatedReason::ViewerCancelled,
                    control_state: ControlState::None,
                    handshake_id: None,
                    cause_id: self.active_cause_id.clone(),
                },
            });
        }
        self.clear_active_control(&mut out);
        self.emit_snapshot(&mut out);
        out
    }

    pub fn accept_request(&mut self, now: Instant) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        if self.role != ControlRole::Sharer {
            return out;
        }
        let Some(req) = self.pending_requester.take() else {
            return out;
        };
        self.request_deadline = None;
        self.controller_source_id = Some(req.source_id);
        self.controller_mri = Some(req.mri);
        self.controller_name = Some(req.name);
        self.active_cause_id = Some(req.cause_id.clone());
        self.state = ControlState::WaitingForControlAck;
        self.ack_deadline = Some(now + ACK_TIMEOUT);
        out.push(SessionOutput::SendProtocol {
            recipients: vec![req.source_id],
            message: ProtocolMessage {
                action: ControlAction::AcceptRequest,
                terminated_reason: TerminatedReason::None,
                control_state: ControlState::WaitingForControlAck,
                handshake_id: None,
                cause_id: Some(req.cause_id),
            },
        });
        self.emit_snapshot(&mut out);
        out
    }

    pub fn deny_request(&mut self) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        if self.role != ControlRole::Sharer {
            return out;
        }
        let Some(req) = self.pending_requester.take() else {
            return out;
        };
        self.request_deadline = None;
        out.push(SessionOutput::SendProtocol {
            recipients: vec![req.source_id],
            message: ProtocolMessage {
                action: ControlAction::RejectRequest,
                terminated_reason: TerminatedReason::SharerDenied,
                control_state: ControlState::None,
                handshake_id: None,
                cause_id: Some(req.cause_id),
            },
        });
        self.emit_snapshot(&mut out);
        out
    }

    pub fn give_control(
        &mut self,
        target_mri: &str,
        roster: &Roster,
        now: Instant,
    ) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        if self.role != ControlRole::Sharer {
            return out;
        }
        let target_src = self
            .capable_viewers
            .values()
            .find(|p| p.mri == target_mri)
            .map(|p| p.data_source_id)
            .or_else(|| roster.data_source_id_of(target_mri));
        let Some(target_src) = target_src else {
            out.push(SessionOutput::Notice(
                "Questo partecipante non supporta ancora il controllo remoto.".to_owned(),
            ));
            return out;
        };

        // If someone else currently has control, revoke it immediately first.
        if let Some(prev) = self.controller_source_id.take() {
            let was_remote = self.state == ControlState::RemoteControlling;
            if was_remote {
                out.push(SessionOutput::ReleaseRemoteModifiers);
            }
            out.push(SessionOutput::SendProtocol {
                recipients: vec![prev],
                message: ProtocolMessage {
                    action: ControlAction::TerminateNoAck,
                    terminated_reason: TerminatedReason::SharerTerminated,
                    control_state: ControlState::None,
                    handshake_id: None,
                    cause_id: self.active_cause_id.clone(),
                },
            });
        }
        self.pending_requester = None;
        self.request_deadline = None;

        let (mri, name) = participant_info(roster, target_src);
        let cause_id = uuid::Uuid::new_v4().to_string();
        self.controller_source_id = Some(target_src);
        self.controller_mri = Some(mri);
        self.controller_name = Some(name);
        self.active_cause_id = Some(cause_id.clone());
        self.state = ControlState::WaitingForControlAck;
        self.ack_deadline = Some(now + ACK_TIMEOUT);

        out.push(SessionOutput::SendProtocol {
            recipients: vec![target_src],
            message: ProtocolMessage {
                action: ControlAction::GiveControl,
                terminated_reason: TerminatedReason::None,
                control_state: ControlState::WaitingForControlAck,
                handshake_id: None,
                cause_id: Some(cause_id),
            },
        });
        self.emit_snapshot(&mut out);
        out
    }

    /// Synchronous kill-switch. Stops injection / releases modifiers immediately before waiting
    /// for remote acknowledgement.
    pub fn stop_control(&mut self, _now: Instant) -> Vec<SessionOutput> {
        let mut out = Vec::new();
        match self.role {
            ControlRole::Sharer => {
                if let Some(peer) = self.controller_source_id.take() {
                    let cause_id = self.active_cause_id.take();
                    if self.state == ControlState::RemoteControlling {
                        out.push(SessionOutput::ReleaseRemoteModifiers);
                    }
                    self.controller_mri = None;
                    self.controller_name = None;
                    self.request_deadline = None;
                    self.ack_deadline = None;
                    self.terminate_peer = None;
                    self.state = ControlState::None;
                    out.push(SessionOutput::SendProtocol {
                        recipients: vec![peer],
                        message: ProtocolMessage {
                            action: ControlAction::Terminate,
                            terminated_reason: TerminatedReason::SharerTerminated,
                            control_state: ControlState::None,
                            handshake_id: None,
                            cause_id,
                        },
                    });
                } else if self.pending_requester.is_some() {
                    return self.deny_request();
                }
            }
            ControlRole::Viewer => {
                if self.state == ControlState::RequestSent {
                    return self.cancel_request();
                }
                if self.state == ControlState::LocalControlling
                    && let Some(sharer) = self.sharer_source_id
                {
                    let cause_id = self.active_cause_id.take();
                    for event in modifier_release_events() {
                        out.push(SessionOutput::SendInput {
                            recipients: vec![sharer],
                            event,
                        });
                    }
                    self.clear_active_control(&mut out);
                    out.push(SessionOutput::SendProtocol {
                        recipients: vec![sharer],
                        message: ProtocolMessage {
                            action: ControlAction::Terminate,
                            terminated_reason: TerminatedReason::ViewerTerminated,
                            control_state: ControlState::None,
                            handshake_id: None,
                            cause_id,
                        },
                    });
                }
            }
            ControlRole::None => {}
        }
        self.emit_snapshot(&mut out);
        out
    }

    pub fn send_local_input(&self, event: RemoteInputEvent) -> Vec<SessionOutput> {
        if self.role != ControlRole::Viewer || self.state != ControlState::LocalControlling {
            return Vec::new();
        }
        let Some(sharer) = self.sharer_source_id else {
            return Vec::new();
        };
        vec![SessionOutput::SendInput {
            recipients: vec![sharer],
            event,
        }]
    }

    pub fn tick(&mut self, now: Instant) -> Vec<SessionOutput> {
        let mut out = Vec::new();

        // Viewer handshake retries.
        if self.role == ControlRole::Viewer
            && !self.sharer_capable
            && let Some(next_at) = self.handshake_next_at
            && now >= next_at
            && let (Some(sharer), Some(id)) = (self.sharer_source_id, self.handshake_id.clone())
        {
            if self.handshake_retries < HANDSHAKE_MAX_RETRIES {
                self.handshake_retries += 1;
                self.handshake_next_at = Some(now + HANDSHAKE_RETRY_INTERVAL);
                out.push(SessionOutput::SendProtocol {
                    recipients: vec![sharer],
                    message: ProtocolMessage {
                        action: ControlAction::Available,
                        terminated_reason: TerminatedReason::None,
                        control_state: ControlState::None,
                        handshake_id: Some(id),
                        cause_id: None,
                    },
                });
            } else {
                self.handshake_next_at = None;
            }
        }

        // 30s request timeout.
        if let Some(deadline) = self.request_deadline
            && now >= deadline
        {
            self.request_deadline = None;
            match self.role {
                ControlRole::Sharer => {
                    if let Some(req) = self.pending_requester.take() {
                        out.push(SessionOutput::SendProtocol {
                            recipients: vec![req.source_id],
                            message: ProtocolMessage {
                                action: ControlAction::RejectRequest,
                                terminated_reason: TerminatedReason::SharerNoResponse,
                                control_state: ControlState::None,
                                handshake_id: None,
                                cause_id: Some(req.cause_id),
                            },
                        });
                    }
                }
                ControlRole::Viewer if self.state == ControlState::RequestSent => {
                    self.clear_active_control(&mut out);
                    out.push(SessionOutput::Notice(
                        "La richiesta di controllo è scaduta senza risposta.".to_owned(),
                    ));
                }
                _ => {}
            }
        }

        // 10s ack timeout.
        if let Some(deadline) = self.ack_deadline
            && now >= deadline
        {
            self.ack_deadline = None;
            if let Some(peer) = self.controller_source_id.or(self.terminate_peer) {
                out.push(SessionOutput::SendProtocol {
                    recipients: vec![peer],
                    message: ProtocolMessage {
                        action: ControlAction::TerminateNoAck,
                        terminated_reason: TerminatedReason::AckTimeout,
                        control_state: ControlState::None,
                        handshake_id: None,
                        cause_id: self.active_cause_id.clone(),
                    },
                });
            }
            self.clear_active_control(&mut out);
            out.push(SessionOutput::Notice(
                "Conferma del controllo scaduta.".to_owned(),
            ));
        }

        self.emit_snapshot(&mut out);
        out
    }
}

fn participant_info(roster: &Roster, source_id: u32) -> (String, String) {
    roster
        .member_by_data_source_id(source_id)
        .map(|m| {
            let name = if m.display_name.is_empty() {
                "Partecipante".to_owned()
            } else {
                m.display_name.clone()
            };
            (m.mri.clone(), name)
        })
        .unwrap_or_else(|| (format!("unknown:{source_id}"), "Partecipante".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_roster() -> Roster {
        let mut roster = Roster::for_self("8:orgid:me");
        roster.apply_snapshot(&json!({
            "type": "MultiPartyEndpoint",
            "sequenceNumber": 1,
            "participants": {
                "8:orgid:me": {
                    "version": 1,
                    "state": "active",
                    "details": { "displayName": "Me" },
                    "endpoints": {
                        "ep-me": {
                            "call": {
                                "mediaStreams": [
                                    { "type": "data", "direction": "sendrecv", "sourceId": 100 }
                                ]
                            }
                        }
                    }
                },
                "8:orgid:alice": {
                    "version": 1,
                    "state": "active",
                    "details": { "displayName": "Alice" },
                    "endpoints": {
                        "ep-alice": {
                            "call": {
                                "mediaStreams": [
                                    { "type": "data", "direction": "sendrecv", "sourceId": 200 }
                                ]
                            }
                        }
                    }
                },
                "8:orgid:bob": {
                    "version": 1,
                    "state": "active",
                    "details": { "displayName": "Bob" },
                    "endpoints": {
                        "ep-bob": {
                            "call": {
                                "mediaStreams": [
                                    { "type": "data", "direction": "sendrecv", "sourceId": 300 }
                                ]
                            }
                        }
                    }
                }
            }
        }));
        roster
    }

    #[test]
    fn mouse_binary_codec_round_trips() {
        let event = RemoteInputEvent::Mouse(RemoteMouseEvent {
            kind: RemoteMouseKind::Button,
            button: RemoteMouseButton::Right,
            button_down: true,
            wheel_button_down: false,
            x: 12345,
            y: 54321,
            wheel_delta: -120,
        });
        let bytes = encode_input(&event);
        assert_eq!(bytes.len(), 7);
        assert_eq!(bytes[0], 1);
        assert_eq!(bytes[1], 2 | (1 << 2) | (1 << 5));
        assert_eq!(bytes[2..4], 12345u16.to_le_bytes());
        assert_eq!(bytes[4..6], 54321u16.to_le_bytes());
        assert_eq!(bytes[6], (-120i8) as u8);
        assert_eq!(decode_input(&bytes), Some(event));
    }

    #[test]
    fn keyboard_binary_codec_round_trips() {
        let event = RemoteInputEvent::Keyboard(RemoteKeyboardEvent {
            code_type: 1,
            vk_code: b'A',
            key_up: true,
            repeat: true,
        });
        let bytes = encode_input(&event);
        assert_eq!(bytes, vec![0, 1 | (1 << 4) | (1 << 5), b'A']);
        assert_eq!(decode_input(&bytes), Some(event));
    }

    #[test]
    fn protocol_envelope_round_trips_and_ignores_other_types() {
        let msg = ProtocolMessage {
            action: ControlAction::Available,
            terminated_reason: TerminatedReason::None,
            control_state: ControlState::None,
            handshake_id: Some("hs-1".to_owned()),
            cause_id: None,
        };
        let encoded = encode_protocol_envelope(&msg);
        assert_eq!(decode_protocol_envelope(&encoded), Some(msg));
        assert!(decode_protocol_envelope(br#"{"type":1,"message":"{}"}"#).is_none());
    }

    #[test]
    fn full_viewer_take_control_handshake() {
        let roster = test_roster();
        let now = Instant::now();
        let mut viewer = RemoteControlSession::new();
        let out = viewer.sync_context(
            Some(100),
            ControlRole::Viewer,
            Some(200),
            &roster,
            true,
            now,
        );
        assert!(out.iter().any(|o| matches!(
            o,
            SessionOutput::SendProtocol { recipients, message }
                if recipients == &[200] && message.action == ControlAction::Available
        )));

        let ack = encode_protocol_envelope(&ProtocolMessage {
            action: ControlAction::AvailableAck,
            ..Default::default()
        });
        viewer.on_protocol(200, &ack, &roster, true, now);
        assert!(viewer.snapshot().sharer_capable);

        let req_out = viewer.request_control(now);
        assert_eq!(viewer.state(), ControlState::RequestSent);
        assert!(req_out.iter().any(|o| matches!(
            o,
            SessionOutput::SendProtocol { message, .. } if message.action == ControlAction::ControlRequest
        )));

        let accept = encode_protocol_envelope(&ProtocolMessage {
            action: ControlAction::AcceptRequest,
            ..Default::default()
        });
        let acc_out = viewer.on_protocol(200, &accept, &roster, true, now);
        assert_eq!(viewer.state(), ControlState::LocalControlling);
        assert!(acc_out.iter().any(|o| matches!(
            o,
            SessionOutput::SendProtocol { message, .. } if message.action == ControlAction::Ack
        )));

        let stop_out = viewer.stop_control(now);
        assert_eq!(viewer.state(), ControlState::None);
        assert_eq!(
            stop_out
                .iter()
                .filter(|o| matches!(o, SessionOutput::SendInput { .. }))
                .count(),
            4
        );
    }

    #[test]
    fn sharer_give_control_enforces_source_id_and_kill_switch() {
        let roster = test_roster();
        let now = Instant::now();
        let mut sharer = RemoteControlSession::new();
        sharer.sync_context(Some(100), ControlRole::Sharer, None, &roster, true, now);

        sharer.give_control("8:orgid:alice", &roster, now);
        assert_eq!(sharer.state(), ControlState::WaitingForControlAck);

        let ack = encode_protocol_envelope(&ProtocolMessage {
            action: ControlAction::Ack,
            control_state: ControlState::LocalControlling,
            ..Default::default()
        });
        sharer.on_protocol(200, &ack, &roster, true, now);
        assert_eq!(sharer.state(), ControlState::RemoteControlling);

        let click = encode_input(&RemoteInputEvent::Mouse(RemoteMouseEvent {
            kind: RemoteMouseKind::Button,
            button: RemoteMouseButton::Left,
            button_down: true,
            wheel_button_down: false,
            x: 1000,
            y: 2000,
            wheel_delta: 0,
        }));

        // Bob (300) must be rejected!
        assert!(sharer.on_control_input(300, &click, now).is_empty());
        // Alice (200) is authorized!
        assert_eq!(sharer.on_control_input(200, &click, now).len(), 1);

        // Instant kill-switch revokes immediately and releases modifiers.
        let stop_out = sharer.stop_control(now);
        assert_eq!(sharer.state(), ControlState::None);
        assert!(matches!(
            stop_out.first(),
            Some(SessionOutput::ReleaseRemoteModifiers)
        ));
        // Further input from Alice is rejected immediately.
        assert!(sharer.on_control_input(200, &click, now).is_empty());
    }

    #[test]
    fn sharer_rate_limits_input_events() {
        let roster = test_roster();
        let now = Instant::now();
        let mut sharer = RemoteControlSession::new();
        sharer.sync_context(Some(100), ControlRole::Sharer, None, &roster, true, now);
        sharer.give_control("8:orgid:alice", &roster, now);
        let ack = encode_protocol_envelope(&ProtocolMessage {
            action: ControlAction::Ack,
            ..Default::default()
        });
        sharer.on_protocol(200, &ack, &roster, true, now);

        let move_bytes = encode_input(&RemoteInputEvent::Mouse(RemoteMouseEvent {
            kind: RemoteMouseKind::Move,
            button: RemoteMouseButton::Left,
            button_down: false,
            wheel_button_down: false,
            x: 100,
            y: 100,
            wheel_delta: 0,
        }));
        let mut accepted = 0;
        for _ in 0..250 {
            accepted += sharer.on_control_input(200, &move_bytes, now).len();
        }
        assert_eq!(accepted, MAX_INPUT_EVENTS_PER_SEC as usize);
    }

    #[test]
    fn timeouts_expire_pending_requests_and_acks() {
        let roster = test_roster();
        let now = Instant::now();
        let mut sharer = RemoteControlSession::new();
        sharer.sync_context(Some(100), ControlRole::Sharer, None, &roster, true, now);
        let req = encode_protocol_envelope(&ProtocolMessage {
            action: ControlAction::ControlRequest,
            cause_id: Some("c1".to_owned()),
            ..Default::default()
        });
        sharer.on_protocol(200, &req, &roster, true, now);
        assert_eq!(
            sharer.snapshot().pending_requester_name.as_deref(),
            Some("Alice")
        );
        let expired = sharer.tick(now + REQUEST_TIMEOUT);
        assert!(sharer.snapshot().pending_requester_name.is_none());
        assert!(expired.iter().any(|o| matches!(
            o,
            SessionOutput::SendProtocol { message, .. }
                if message.action == ControlAction::RejectRequest
                    && message.terminated_reason == TerminatedReason::SharerNoResponse
        )));

        sharer.give_control("8:orgid:alice", &roster, now + REQUEST_TIMEOUT);
        let ack_expired = sharer.tick(now + REQUEST_TIMEOUT + ACK_TIMEOUT);
        assert_eq!(sharer.state(), ControlState::None);
        assert!(ack_expired.iter().any(|o| matches!(
            o,
            SessionOutput::SendProtocol { message, .. }
                if message.action == ControlAction::TerminateNoAck
                    && message.terminated_reason == TerminatedReason::AckTimeout
        )));
    }

    #[test]
    fn keymaps_cover_common_keys() {
        assert_eq!(gpui_key_to_vk("a"), Some(b'A'));
        assert_eq!(gpui_key_to_vk("enter"), Some(0x0d));
        assert_eq!(gpui_key_to_vk("platform"), Some(VK_LWIN));
        assert_eq!(gpui_key_to_vk("f5"), Some(0x74));
        assert_eq!(vk_to_macos_keycode(b'A'), Some(0));
        assert_eq!(vk_to_macos_keycode(0x0d), Some(36));
        assert_eq!(vk_to_macos_keycode(VK_LWIN), Some(55));
        assert_eq!(vk_to_macos_keycode(0x25), Some(123));
    }
}
