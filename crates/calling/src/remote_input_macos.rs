use std::collections::HashSet;
use std::ffi::c_void;
use std::ptr;

use super::clamp_to_bounds;
use crate::remote_control::{
    RemoteInputEvent, RemoteKeyboardEvent, RemoteMouseButton, RemoteMouseEvent, RemoteMouseKind,
    vk_to_macos_keycode,
};
use crate::screen::{ShareKind, ShareSource};

type CFTypeRef = *const c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFStringRef = *const c_void;
type CFBooleanRef = *const c_void;
type CGEventRef = *mut c_void;
type CGEventSourceRef = *const c_void;

type CGDirectDisplayID = u32;
type CGWindowID = u32;
type CGWindowListOption = u32;
type CGEventType = u32;
type CGMouseButton = u32;
type CGScrollEventUnit = u32;
type CGEventTapLocation = u32;
type CGEventFlags = u64;
type CGKeyCode = u16;
type CFIndex = isize;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

const K_CG_WINDOW_LIST_OPTION_INCLUDING_WINDOW: CGWindowListOption = 1 << 3;
const K_CG_HID_EVENT_TAP: CGEventTapLocation = 0;
const K_CG_SCROLL_EVENT_UNIT_LINE: CGScrollEventUnit = 1;

const K_CG_EVENT_LEFT_MOUSE_DOWN: CGEventType = 1;
const K_CG_EVENT_LEFT_MOUSE_UP: CGEventType = 2;
const K_CG_EVENT_RIGHT_MOUSE_DOWN: CGEventType = 3;
const K_CG_EVENT_RIGHT_MOUSE_UP: CGEventType = 4;
const K_CG_EVENT_MOUSE_MOVED: CGEventType = 5;
const K_CG_EVENT_LEFT_MOUSE_DRAGGED: CGEventType = 6;
const K_CG_EVENT_RIGHT_MOUSE_DRAGGED: CGEventType = 7;
const K_CG_EVENT_OTHER_MOUSE_DOWN: CGEventType = 25;
const K_CG_EVENT_OTHER_MOUSE_UP: CGEventType = 26;
const K_CG_EVENT_OTHER_MOUSE_DRAGGED: CGEventType = 27;

const K_CG_MOUSE_BUTTON_LEFT: CGMouseButton = 0;
const K_CG_MOUSE_BUTTON_RIGHT: CGMouseButton = 1;
const K_CG_MOUSE_BUTTON_CENTER: CGMouseButton = 2;

const K_CG_EVENT_FLAG_MASK_SHIFT: CGEventFlags = 0x0002_0000;
const K_CG_EVENT_FLAG_MASK_CONTROL: CGEventFlags = 0x0004_0000;
const K_CG_EVENT_FLAG_MASK_ALTERNATE: CGEventFlags = 0x0008_0000;
const K_CG_EVENT_FLAG_MASK_COMMAND: CGEventFlags = 0x0010_0000;

const KEYCODE_COMMAND: CGKeyCode = 55;
const KEYCODE_SHIFT: CGKeyCode = 56;
const KEYCODE_OPTION: CGKeyCode = 58;
const KEYCODE_CONTROL: CGKeyCode = 59;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: CFBooleanRef;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: CFIndex,
        key_callbacks: CFTypeRef,
        value_callbacks: CFTypeRef,
    ) -> CFDictionaryRef;
    fn CFDictionaryGetValue(dict: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
    fn CFArrayGetCount(array: CFArrayRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(array: CFArrayRef, idx: CFIndex) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGWindowBounds: CFStringRef;
    fn CGMainDisplayID() -> CGDirectDisplayID;
    fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    fn CGWindowListCopyWindowInfo(
        option: CGWindowListOption,
        relative_to_window: CGWindowID,
    ) -> CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut CGRect) -> bool;
    fn CGEventCreateMouseEvent(
        source: CGEventSourceRef,
        mouse_type: CGEventType,
        mouse_cursor_position: CGPoint,
        mouse_button: CGMouseButton,
    ) -> CGEventRef;
    fn CGEventCreateScrollWheelEvent(
        source: CGEventSourceRef,
        units: CGScrollEventUnit,
        wheel_count: u32,
        wheel1: i32,
    ) -> CGEventRef;
    fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        virtual_key: CGKeyCode,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: CGEventFlags);
    fn CGEventPost(tap: CGEventTapLocation, event: CGEventRef);
}

pub fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

pub fn prompt_accessibility_permission() -> bool {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt as CFTypeRef];
        let values = [kCFBooleanTrue as CFTypeRef];
        let dict = CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            ptr::null(),
            ptr::null(),
        );
        if dict.is_null() {
            return AXIsProcessTrusted();
        }
        let trusted = AXIsProcessTrustedWithOptions(dict);
        CFRelease(dict);
        trusted
    }
}

fn modifier_flag(keycode: CGKeyCode) -> Option<CGEventFlags> {
    match keycode {
        KEYCODE_SHIFT => Some(K_CG_EVENT_FLAG_MASK_SHIFT),
        KEYCODE_CONTROL => Some(K_CG_EVENT_FLAG_MASK_CONTROL),
        KEYCODE_OPTION => Some(K_CG_EVENT_FLAG_MASK_ALTERNATE),
        KEYCODE_COMMAND => Some(K_CG_EVENT_FLAG_MASK_COMMAND),
        _ => None,
    }
}

fn resolve_bounds(source: &ShareSource) -> Option<(f64, f64, f64, f64)> {
    unsafe {
        match source.kind {
            ShareKind::Screen => {
                let mut rect = CGDisplayBounds(source.id as CGDirectDisplayID);
                if rect.size.width <= 0.0 || rect.size.height <= 0.0 {
                    rect = CGDisplayBounds(CGMainDisplayID());
                }
                (rect.size.width > 0.0 && rect.size.height > 0.0).then_some((
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.width,
                    rect.size.height,
                ))
            }
            ShareKind::Window => {
                let info = CGWindowListCopyWindowInfo(
                    K_CG_WINDOW_LIST_OPTION_INCLUDING_WINDOW,
                    source.id as CGWindowID,
                );
                if info.is_null() {
                    return None;
                }
                let mut bounds = None;
                if CFArrayGetCount(info) > 0 {
                    let entry = CFArrayGetValueAtIndex(info, 0) as CFDictionaryRef;
                    if !entry.is_null() {
                        let dict = CFDictionaryGetValue(entry, kCGWindowBounds as CFTypeRef)
                            as CFDictionaryRef;
                        if !dict.is_null() {
                            let mut rect = CGRect::default();
                            if CGRectMakeWithDictionaryRepresentation(dict, &mut rect)
                                && rect.size.width > 0.0
                                && rect.size.height > 0.0
                            {
                                bounds = Some((
                                    rect.origin.x,
                                    rect.origin.y,
                                    rect.size.width,
                                    rect.size.height,
                                ));
                            }
                        }
                    }
                }
                CFRelease(info);
                bounds
            }
        }
    }
}

#[derive(Default)]
pub struct PlatformInjector {
    share_source: Option<ShareSource>,
    held_modifiers: HashSet<CGKeyCode>,
    left_down: bool,
    right_down: bool,
    middle_down: bool,
    last_point: CGPoint,
}

impl PlatformInjector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_share_source(&mut self, source: Option<ShareSource>) {
        if source.is_none() {
            self.stop();
        }
        self.share_source = source;
    }

    fn current_flags(&self) -> CGEventFlags {
        let mut flags = 0u64;
        for keycode in &self.held_modifiers {
            if let Some(flag) = modifier_flag(*keycode) {
                flags |= flag;
            }
        }
        flags
    }

    pub fn inject(&mut self, event: &RemoteInputEvent) {
        if !accessibility_trusted() {
            return;
        }
        match *event {
            RemoteInputEvent::Mouse(mouse) => self.inject_mouse(mouse),
            RemoteInputEvent::Keyboard(key) => self.inject_keyboard(key),
        }
    }

    fn inject_mouse(&mut self, mouse: RemoteMouseEvent) {
        let Some(source) = self.share_source.as_ref() else {
            return;
        };
        let Some(bounds) = resolve_bounds(source) else {
            return;
        };
        let Some((px, py)) = clamp_to_bounds(mouse.x, mouse.y, bounds) else {
            return;
        };
        let point = CGPoint { x: px, y: py };
        self.last_point = point;
        let flags = self.current_flags();

        match mouse.kind {
            RemoteMouseKind::Move => {
                let (event_type, button) = if self.left_down {
                    (K_CG_EVENT_LEFT_MOUSE_DRAGGED, K_CG_MOUSE_BUTTON_LEFT)
                } else if self.right_down {
                    (K_CG_EVENT_RIGHT_MOUSE_DRAGGED, K_CG_MOUSE_BUTTON_RIGHT)
                } else if self.middle_down {
                    (K_CG_EVENT_OTHER_MOUSE_DRAGGED, K_CG_MOUSE_BUTTON_CENTER)
                } else {
                    (K_CG_EVENT_MOUSE_MOVED, K_CG_MOUSE_BUTTON_LEFT)
                };
                self.post_mouse(event_type, point, button, flags);
            }
            RemoteMouseKind::Button => {
                let (event_type, button) = match (mouse.button, mouse.button_down) {
                    (RemoteMouseButton::Left, true) => {
                        self.left_down = true;
                        (K_CG_EVENT_LEFT_MOUSE_DOWN, K_CG_MOUSE_BUTTON_LEFT)
                    }
                    (RemoteMouseButton::Left, false) => {
                        self.left_down = false;
                        (K_CG_EVENT_LEFT_MOUSE_UP, K_CG_MOUSE_BUTTON_LEFT)
                    }
                    (RemoteMouseButton::Right, true) => {
                        self.right_down = true;
                        (K_CG_EVENT_RIGHT_MOUSE_DOWN, K_CG_MOUSE_BUTTON_RIGHT)
                    }
                    (RemoteMouseButton::Right, false) => {
                        self.right_down = false;
                        (K_CG_EVENT_RIGHT_MOUSE_UP, K_CG_MOUSE_BUTTON_RIGHT)
                    }
                    (RemoteMouseButton::Middle, true) => {
                        self.middle_down = true;
                        (K_CG_EVENT_OTHER_MOUSE_DOWN, K_CG_MOUSE_BUTTON_CENTER)
                    }
                    (RemoteMouseButton::Middle, false) => {
                        self.middle_down = false;
                        (K_CG_EVENT_OTHER_MOUSE_UP, K_CG_MOUSE_BUTTON_CENTER)
                    }
                };
                self.post_mouse(event_type, point, button, flags);
            }
            RemoteMouseKind::Wheel => {
                let lines = if mouse.wheel_delta > 0 {
                    3
                } else if mouse.wheel_delta < 0 {
                    -3
                } else {
                    return;
                };
                unsafe {
                    let ev = CGEventCreateScrollWheelEvent(
                        ptr::null(),
                        K_CG_SCROLL_EVENT_UNIT_LINE,
                        1,
                        lines,
                    );
                    if !ev.is_null() {
                        CGEventSetFlags(ev, flags);
                        CGEventPost(K_CG_HID_EVENT_TAP, ev);
                        CFRelease(ev);
                    }
                }
            }
        }
    }

    fn post_mouse(
        &self,
        event_type: CGEventType,
        point: CGPoint,
        button: CGMouseButton,
        flags: CGEventFlags,
    ) {
        unsafe {
            let ev = CGEventCreateMouseEvent(ptr::null(), event_type, point, button);
            if !ev.is_null() {
                CGEventSetFlags(ev, flags);
                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                CFRelease(ev);
            }
        }
    }

    fn inject_keyboard(&mut self, key: RemoteKeyboardEvent) {
        let Some(keycode) = vk_to_macos_keycode(key.vk_code) else {
            return;
        };
        let key_down = !key.key_up;
        if modifier_flag(keycode).is_some() {
            if key_down {
                self.held_modifiers.insert(keycode);
            } else {
                self.held_modifiers.remove(&keycode);
            }
        }
        let flags = self.current_flags();
        unsafe {
            let ev = CGEventCreateKeyboardEvent(ptr::null(), keycode, key_down);
            if !ev.is_null() {
                CGEventSetFlags(ev, flags);
                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                CFRelease(ev);
            }
        }
    }

    pub fn release_all_modifiers(&mut self) {
        let held: Vec<CGKeyCode> = self.held_modifiers.drain().collect();
        if !accessibility_trusted() {
            return;
        }
        for keycode in held {
            unsafe {
                let ev = CGEventCreateKeyboardEvent(ptr::null(), keycode, false);
                if !ev.is_null() {
                    CGEventSetFlags(ev, 0);
                    CGEventPost(K_CG_HID_EVENT_TAP, ev);
                    CFRelease(ev);
                }
            }
        }
    }

    pub fn stop(&mut self) {
        if self.left_down {
            self.left_down = false;
            if accessibility_trusted() {
                self.post_mouse(
                    K_CG_EVENT_LEFT_MOUSE_UP,
                    self.last_point,
                    K_CG_MOUSE_BUTTON_LEFT,
                    0,
                );
            }
        }
        if self.right_down {
            self.right_down = false;
            if accessibility_trusted() {
                self.post_mouse(
                    K_CG_EVENT_RIGHT_MOUSE_UP,
                    self.last_point,
                    K_CG_MOUSE_BUTTON_RIGHT,
                    0,
                );
            }
        }
        if self.middle_down {
            self.middle_down = false;
            if accessibility_trusted() {
                self.post_mouse(
                    K_CG_EVENT_OTHER_MOUSE_UP,
                    self.last_point,
                    K_CG_MOUSE_BUTTON_CENTER,
                    0,
                );
            }
        }
        self.release_all_modifiers();
    }
}
