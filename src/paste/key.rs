//! The simulated `Command + V`.
//!
//! Only `V` is posted, carrying the `Command` flag. Pressing a fake `Command`
//! as well would reach our own listener as a change of modifier, and
//! `handy-keys` would then get the real `Command` key backwards.

use std::time::Instant;

use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGKeyCode,
};

use super::layout::key_that_types_v;
use super::{KeyError, PasteKey};
use crate::hotkey::OwnKeys;

/// The bit of the left `Command` key. A real key press always has it, and some
/// apps look only at it.
const LEFT_COMMAND: u64 = 0x0008;

/// Presses `Command + V` for the app in front.
#[derive(Debug)]
pub struct CommandV {
    own_keys: OwnKeys,
}

impl CommandV {
    pub fn new(own_keys: OwnKeys) -> Self {
        Self { own_keys }
    }
}

impl PasteKey for CommandV {
    fn press(&self) -> Result<(), KeyError> {
        if !handy_keys::check_accessibility() {
            return Err(KeyError::PermissionDenied);
        }
        let events = paste_events(key_that_types_v()).ok_or(KeyError::Failed)?;
        self.own_keys.expect_paste(Instant::now());
        for event in &events {
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event));
        }
        Ok(())
    }
}

fn command() -> CGEventFlags {
    CGEventFlags::MaskCommand | CGEventFlags(LEFT_COMMAND)
}

/// The press and the release, ready to be posted.
fn paste_events(key: CGKeyCode) -> Option<[CFRetained<CGEvent>; 2]> {
    // A private source does not mix in the keys the user is holding.
    let source = CGEventSource::new(CGEventSourceStateID::Private)?;
    // By default the system may ignore the real keyboard for a moment after a
    // simulated event, and the release of the shortcut would be lost.
    CGEventSource::set_local_events_suppression_interval(Some(&source), 0.0);
    Some([
        command_key(&source, key, true)?,
        command_key(&source, key, false)?,
    ])
}

fn command_key(
    source: &CGEventSource,
    key: CGKeyCode,
    is_key_down: bool,
) -> Option<CFRetained<CGEvent>> {
    let event = CGEvent::new_keyboard_event(Some(source), key, is_key_down)?;
    hold_only_command(&event);
    Some(event)
}

/// Replaces whatever modifiers the event has. The user may still be holding
/// `Option`, and the app in front must not receive `Command + Option + V`.
fn hold_only_command(event: &CGEvent) {
    CGEvent::set_flags(Some(event), command());
}

#[cfg(test)]
mod tests {
    use objc2_core_graphics::{CGEventField, CGEventType};

    use super::super::layout::US_V;
    use super::*;

    // These build the events and never post them.

    #[test]
    fn the_events_are_a_press_and_a_release_of_the_same_key() {
        let events = paste_events(US_V).unwrap();
        let types = events.each_ref().map(|e| CGEvent::r#type(Some(e)));
        assert_eq!(types, [CGEventType::KeyDown, CGEventType::KeyUp]);
        let keys = events
            .each_ref()
            .map(|e| CGEvent::integer_value_field(Some(e), CGEventField::KeyboardEventKeycode));
        assert_eq!(keys, [i64::from(US_V); 2]);
    }

    #[test]
    fn the_events_carry_command_and_no_other_modifier() {
        for event in &paste_events(US_V).unwrap() {
            assert_eq!(CGEvent::flags(Some(event)), command());
        }
    }

    #[test]
    fn a_held_option_does_not_leak_into_the_event() {
        let source = CGEventSource::new(CGEventSourceStateID::Private).unwrap();
        let event = CGEvent::new_keyboard_event(Some(&source), US_V, true).unwrap();
        let held = CGEventFlags::MaskAlternate | CGEventFlags::MaskShift;
        CGEvent::set_flags(Some(&event), held);
        hold_only_command(&event);
        assert_eq!(CGEvent::flags(Some(&event)), command());
    }
}
