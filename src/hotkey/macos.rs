//! The keyboard and the Accessibility permission of the real system.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use handy_keys::{KeyEvent, KeyboardListener};
use objc2_core_graphics::{
    CGEvent, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType,
};

use super::EscapeBlock;
use super::watch::System;
use crate::focus;

pub(super) struct MacOs {
    escape: EscapeBlock,
    listener: Option<KeyboardListener>,
    changes: PermissionChanges,
}

impl MacOs {
    pub fn new(escape: EscapeBlock) -> Self {
        Self {
            escape,
            listener: None,
            changes: PermissionChanges::follow(),
        }
    }
}

impl System for MacOs {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wait(&mut self, time: Duration) {
        thread::sleep(time);
    }

    fn connect(&mut self) -> handy_keys::Result<()> {
        let blocked = Arc::clone(&self.escape.0);
        self.listener = Some(KeyboardListener::new_with_blocking(blocked)?);
        Ok(())
    }

    fn disconnect(&mut self) {
        self.listener = None;
    }

    fn next_key(&mut self, limit: Duration) -> handy_keys::Result<KeyEvent> {
        match &self.listener {
            Some(listener) => listener.recv_timeout(limit),
            None => Err(handy_keys::Error::EventLoopNotRunning),
        }
    }

    fn permissions_changed(&mut self) -> bool {
        self.changes.any()
    }

    fn has_permission(&mut self) -> bool {
        may_filter_events()
    }

    fn ask_for_permission(&mut self) {
        focus::request_permission();
    }
}

/// Whether macOS lets this app have an active event tap, which is what the
/// Accessibility permission is for.
///
/// `AXIsProcessTrusted` is not enough, because it may go on saying yes after the
/// permission was taken away. Creating a tap asks the window server, so call
/// this after a change and never in a loop: frequent questions about event taps
/// have brought whole Macs down (<https://github.com/cjpais/Handy/issues/1827>).
fn may_filter_events() -> bool {
    unsafe extern "C-unwind" fn let_through(
        _: CGEventTapProxy,
        _: CGEventType,
        event: NonNull<CGEvent>,
        _: *mut c_void,
    ) -> *mut CGEvent {
        event.as_ptr()
    }
    // Safety: the callback only gives the event back, and needs no context.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::Default,
            // No real key or click has this type.
            1 << CGEventType::Null.0,
            Some(let_through),
            ptr::null_mut(),
        )
    };
    let Some(tap) = tap else { return false };
    tap.invalidate();
    true
}

/// macOS posts it after any app gains or loses a permission.
const ACCESS_CHANGED: &CStr = c"com.apple.tcc.access.changed";
const NOTIFY_STATUS_OK: u32 = 0;

// Declared in `notify.h`. See `man 3 notify`.
unsafe extern "C" {
    fn notify_register_check(name: *const c_char, out_token: *mut c_int) -> u32;
    safe fn notify_check(token: c_int, check: &mut c_int) -> u32;
    safe fn notify_cancel(token: c_int) -> u32;
}

/// Follows [`ACCESS_CHANGED`] by looking at memory shared with macOS, which is
/// cheap enough to do after every key.
struct PermissionChanges {
    token: Option<c_int>,
}

impl PermissionChanges {
    fn follow() -> Self {
        let mut token = 0;
        // Safety: the name ends in a zero byte and the token is ours.
        let status = unsafe { notify_register_check(ACCESS_CHANGED.as_ptr(), &raw mut token) };
        if status != NOTIFY_STATUS_OK {
            log::warn!("changes of the Accessibility permission may go unnoticed: {status}");
            return Self { token: None };
        }
        let mut changes = Self { token: Some(token) };
        // The first answer is always yes.
        changes.any();
        changes
    }

    fn any(&mut self) -> bool {
        let Some(token) = self.token else {
            return false;
        };
        let mut changed = 0;
        notify_check(token, &mut changed) == NOTIFY_STATUS_OK && changed != 0
    }
}

impl Drop for PermissionChanges {
    fn drop(&mut self) {
        if let Some(token) = self.token {
            notify_cancel(token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_accepts_to_tell_about_permission_changes() {
        assert!(PermissionChanges::follow().token.is_some());
    }
}
