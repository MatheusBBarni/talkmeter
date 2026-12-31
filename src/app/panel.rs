//! Keeps the floating window away from the keyboard.
//!
//! GPUI opens `WindowKind::PopUp` as an `NSPanel` that does not activate the
//! app, but its class answers "yes" to `canBecomeKeyWindow`, so one click on
//! the window would take the keyboard from the app where the user types.
//! GPUI 0.3.0 has no option for that, so we replace that answer.
//!
//! The replacement goes on the class and not on one instance, because AppKit
//! can swap the class of an instance to observe it. Panels that do activate
//! the app, such as GPUI dialogs, keep the original answer.

use gpui::{DisplayId, Window};
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{MainThreadMarker, msg_send, rc::Retained, sel};
use objc2_app_kit::{NSScreen, NSView, NSWindow, NSWindowStyleMask, NSWorkspace};
use objc2_foundation::{NSNumber, ns_string};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use thiserror::Error;

/// Class that `gpui_platform_macos` 0.3.0 registers for every panel.
const GPUI_PANEL: &std::ffi::CStr = c"GPUIPanel";

#[derive(Debug, Error)]
pub enum PanelError {
    #[error("GPUI did not register its panel class")]
    ClassNotFound,
    #[error("the GPUI panel class does not define {0} itself")]
    MethodNotFound(&'static str),
    #[error("this window has no native panel behind it")]
    NoNativeWindow,
    #[error("the panel could still take the keyboard")]
    CouldTakeTheKeyboard,
}

/// Stops every GPUI pop-up of this process from taking the keyboard.
///
/// Call it once, before opening the first pop-up.
pub fn keep_popups_away_from_the_keyboard(_: MainThreadMarker) -> Result<(), PanelError> {
    let class = AnyClass::get(GPUI_PANEL).ok_or(PanelError::ClassNotFound)?;
    for (selector, name) in [
        (sel!(canBecomeKeyWindow), "canBecomeKeyWindow"),
        (sel!(canBecomeMainWindow), "canBecomeMainWindow"),
    ] {
        // Only touch a method of this very class: changing an inherited one
        // would reach every panel of AppKit.
        let methods = class.instance_methods();
        let method = methods
            .iter()
            .find(|method| method.name() == selector)
            .ok_or(PanelError::MethodNotFound(name))?;
        let answer: extern "C-unwind" fn(&AnyObject, Sel) -> Bool = unless_it_is_a_popup;
        // SAFETY: the new function has the signature of both methods, which
        // take no arguments and return `BOOL`, and GPUI windows only live on
        // the main thread, where we are.
        unsafe {
            let answer =
                std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel) -> Bool, Imp>(answer);
            method.set_implementation(answer);
        }
    }
    Ok(())
}

extern "C-unwind" fn unless_it_is_a_popup(panel: &AnyObject, _: Sel) -> Bool {
    // SAFETY: this only runs as a method of `GPUIPanel`, a subclass of `NSPanel`.
    let style: NSWindowStyleMask = unsafe { msg_send![panel, styleMask] };
    Bool::new(!style.contains(NSWindowStyleMask::NonactivatingPanel))
}

/// Puts a window that GPUI created hidden on the screen, above the other apps.
///
/// It refuses to show a window that could take the keyboard: no window at all
/// is better than the text of the user going to the wrong place.
pub fn show_without_focus(window: &Window) -> Result<(), PanelError> {
    let panel = native_window(window)?;
    if panel.canBecomeKeyWindow() {
        return Err(PanelError::CouldTakeTheKeyboard);
    }
    // Our app is never the active one, and a panel may hide itself then.
    panel.setHidesOnDeactivate(false);
    panel.orderFrontRegardless();
    Ok(())
}

/// The keyboard, as the floating window sees it. The demo prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardOwner {
    /// Name of the app that is in front.
    pub front_app: Option<String>,
    /// Whether our window has the keyboard. It must never be true.
    pub is_our_window: bool,
}

pub fn keyboard_owner(window: &Window) -> Result<KeyboardOwner, PanelError> {
    let is_our_window = native_window(window)?.isKeyWindow();
    let front_app = NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.localizedName())
        .map(|name| name.to_string());
    Ok(KeyboardOwner {
        front_app,
        is_our_window,
    })
}

/// The display of the window that has the keyboard, in any app.
pub fn display_in_use() -> Option<DisplayId> {
    let screen = NSScreen::mainScreen(MainThreadMarker::new()?)?;
    let number = screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?
        .downcast::<NSNumber>()
        .ok()?;
    Some(DisplayId::new(number.unsignedIntValue().into()))
}

/// Whether the user asked macOS for less motion.
pub fn wants_less_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

fn native_window(window: &Window) -> Result<Retained<NSWindow>, PanelError> {
    let handle = HasWindowHandle::window_handle(window).map_err(|_| PanelError::NoNativeWindow)?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return Err(PanelError::NoNativeWindow);
    };
    // SAFETY: GPUI hands out its live `NSView`, and `window` keeps it alive.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    view.window().ok_or(PanelError::NoNativeWindow)
}

#[cfg(test)]
mod tests {
    use objc2::runtime::ClassBuilder;

    use super::*;

    extern "C-unwind" fn popup_style(_: &AnyObject, _: Sel) -> NSWindowStyleMask {
        NSWindowStyleMask::Titled | NSWindowStyleMask::NonactivatingPanel
    }

    extern "C-unwind" fn dialog_style(_: &AnyObject, _: Sel) -> NSWindowStyleMask {
        NSWindowStyleMask::Titled
    }

    /// An object of a subclass of the real `GPUIPanel` that only fakes its style.
    ///
    /// It is allocated and never initialized, so no window exists and nothing
    /// reaches the screen. It leaks on purpose: GPUI's `dealloc` needs a
    /// window that was really opened.
    fn uninitialized_panel(
        name: &std::ffi::CStr,
        style: extern "C-unwind" fn(&AnyObject, Sel) -> NSWindowStyleMask,
    ) -> &'static AnyObject {
        let panel = AnyClass::get(GPUI_PANEL).expect("GPUI registers its classes at load");
        let mut class = ClassBuilder::new(name, panel).expect("the name is free");
        // SAFETY: the signature is the one of `styleMask`.
        unsafe {
            class.add_method(sel!(styleMask), style as extern "C-unwind" fn(_, _) -> _);
        }
        let class = class.register();
        // SAFETY: `alloc` returns a zeroed object that we never release.
        unsafe {
            let object: *mut AnyObject = msg_send![class, alloc];
            object.as_ref().expect("alloc does not fail")
        }
    }

    fn can_take_the_keyboard(panel: &AnyObject) -> [bool; 2] {
        // SAFETY: both methods take no arguments and return `BOOL`.
        unsafe {
            [
                msg_send![panel, canBecomeKeyWindow],
                msg_send![panel, canBecomeMainWindow],
            ]
        }
    }

    #[test]
    fn only_popups_lose_the_right_to_the_keyboard() {
        // Links the crate that registers the panel class.
        let _ = gpui_platform::application;
        let popup = uninitialized_panel(c"TestPopUp", popup_style);
        let dialog = uninitialized_panel(c"TestDialog", dialog_style);
        assert_eq!(
            can_take_the_keyboard(popup),
            [true, true],
            "GPUI alone lets a pop-up take the keyboard; if this fails, the guard may be gone for good"
        );

        // SAFETY: no window exists in this process, so nothing races with us.
        let marker = unsafe { MainThreadMarker::new_unchecked() };
        keep_popups_away_from_the_keyboard(marker).unwrap();

        assert_eq!(can_take_the_keyboard(popup), [false, false]);
        assert_eq!(can_take_the_keyboard(dialog), [true, true]);
    }
}
