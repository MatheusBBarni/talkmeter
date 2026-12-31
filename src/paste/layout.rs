//! Finds the key that types `V` in the keyboard layout in use.

use std::ptr::{self, NonNull};
use std::sync::mpsc;
use std::time::Duration;

use dispatch2::DispatchQueue;
use objc2_core_foundation::{CFData, CFRetained, CFString, CFType};
use objc2_core_graphics::CGKeyCode;

/// Where `V` is on a US keyboard, and on most of the others.
pub(super) const US_V: CGKeyCode = 0x09;
/// Virtual key codes of a keyboard go up to here.
const LAST_KEY: CGKeyCode = 0x7F;
/// How long the main thread has to answer before we assume a US keyboard.
const MAIN_THREAD_TIMEOUT: Duration = Duration::from_millis(200);

// Constants of `UCKeyTranslate`, from `UnicodeUtilities.h` and `Events.h`.
const ACTION_DISPLAY: u16 = 3;
const COMMAND_HELD: u32 = 1;
const NO_DEAD_KEYS: u32 = 1;

// From `TextInputSources.h` and `UnicodeUtilities.h`.
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;

    fn TISCopyCurrentKeyboardLayoutInputSource() -> Option<NonNull<CFType>>;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const CFType;
    safe fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead_keys: *mut u32,
        capacity: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
}

/// Asks the main thread, the only one where an app may read the layout.
///
/// Never call it from the main thread, which would be waiting for itself.
pub(super) fn key_that_types_v() -> CGKeyCode {
    let (sender, answer) = mpsc::channel();
    DispatchQueue::main().exec_async(move || {
        // Nobody listens any more when the answer comes too late.
        let _ = sender.send(current_v());
    });
    answer
        .recv_timeout(MAIN_THREAD_TIMEOUT)
        .ok()
        .flatten()
        .unwrap_or(US_V)
}

fn current_v() -> Option<CGKeyCode> {
    // Safety: a "copy" function hands over one reference.
    let source = unsafe { CFRetained::from_raw(TISCopyCurrentKeyboardLayoutInputSource()?) };
    v_in(&source)
}

fn v_in(source: &CFType) -> Option<CGKeyCode> {
    // Safety: the property belongs to the source, which outlives this use.
    let data =
        unsafe { TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData).as_ref() }?;
    let layout = data.downcast_ref::<CFData>()?;
    std::iter::once(US_V)
        .chain(0..=LAST_KEY)
        .find(|key| types_v(layout, *key))
}

/// Whether the key types `V` with `Command` held. Some layouts change with it,
/// such as "Dvorak - QWERTY Command".
fn types_v(layout: &CFData, key: CGKeyCode) -> bool {
    let mut dead_keys = 0;
    let mut text = [0_u16; 4];
    let mut length = 0;
    // Safety: the layout is alive, and every pointer is valid for writes of
    // the size we give.
    let status = unsafe {
        UCKeyTranslate(
            layout.byte_ptr(),
            key,
            ACTION_DISPLAY,
            COMMAND_HELD,
            u32::from(LMGetKbdType()),
            NO_DEAD_KEYS,
            ptr::from_mut(&mut dead_keys),
            text.len(),
            ptr::from_mut(&mut length),
            text.as_mut_ptr(),
        )
    };
    status == 0 && length == 1 && matches!(char::from_u32(text[0].into()), Some('v' | 'V'))
}

#[cfg(test)]
mod tests {
    use objc2_core_foundation::CFArray;

    use super::*;

    unsafe extern "C" {
        static kTISPropertyInputSourceID: &'static CFString;
        fn TISCreateInputSourceList(
            filter: *const CFType,
            all_installed: u8,
        ) -> Option<NonNull<CFArray<CFType>>>;
    }

    /// Reads layouts that come with macOS. It does not switch to any of them.
    #[test]
    fn v_is_found_where_each_layout_has_it() {
        // Safety: a "create" function hands over one reference.
        let sources =
            unsafe { CFRetained::from_raw(TISCreateInputSourceList(ptr::null(), 1).unwrap()) };
        let v = |name: &str| {
            let wanted = format!("com.apple.keylayout.{name}");
            let source = sources.iter().find(|source| {
                // Safety: every source has an identifier, which it owns.
                let id = unsafe {
                    TISGetInputSourceProperty(source, kTISPropertyInputSourceID).as_ref()
                };
                id.and_then(|id| id.downcast_ref::<CFString>())
                    .is_some_and(|id| id.to_string() == wanted)
            });
            v_in(&source.unwrap_or_else(|| panic!("{name} is not installed")))
        };
        for name in ["US", "ABC", "Brazilian-ABNT2", "French", "Russian"] {
            assert_eq!(v(name), Some(US_V), "{name}");
        }
        assert_eq!(v("Dvorak"), Some(0x2F));
        assert_eq!(v("DVORAK-QWERTYCMD"), Some(US_V));
    }
}
