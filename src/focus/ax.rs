//! Asks the macOS Accessibility API about the element with the focus.

use std::path::Path;
use std::ptr::{self, NonNull};

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_application_services::{
    AXError, AXIsProcessTrustedWithOptions, AXUIElement, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType};

use super::{Element, Facts, Focused, classify};
use crate::core::overlay::FieldStatus;

/// An app that is busy must not hold the text back for long.
const ANSWER_TIMEOUT_SECS: f32 = 0.5;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    /// Declared in `CarbonEventsCore.h`.
    safe fn IsSecureEventInputEnabled() -> u8;
}

/// Asks macOS to tell the user that the app needs the Accessibility permission.
///
/// The notice opens by itself, only while the permission is missing, and this
/// does not wait for an answer. It also puts the app in the list of the system
/// settings.
/// See <https://developer.apple.com/documentation/applicationservices/1459186-axisprocesstrustedwithoptions>.
///
/// No test may call it, because the notice shows up on the screen of whoever
/// runs the test.
pub fn request_permission() {
    // Safety: a constant of the system, never changed.
    let prompt = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::from_slices(&[prompt], &[CFBoolean::new(true)]);
    // Safety: the option takes a boolean.
    let granted = unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) };
    log::info!("asked for the Accessibility permission, already granted: {granted}");
}

/// Checks the element with the focus right now.
///
/// This talks to another process and can take up to a few times
/// [`ANSWER_TIMEOUT_SECS`], so it never runs on the UI thread.
pub fn field_status() -> FieldStatus {
    let facts = autoreleasepool(|_| facts());
    log::debug!("focus: {facts:?}");
    classify(&facts)
}

/// Collects the facts and changes nothing, except that an Electron app is
/// asked to build its accessibility tree.
pub(super) fn facts() -> Facts {
    let mut facts = Facts {
        secure_input: IsSecureEventInputEnabled() != 0,
        web_based: false,
        focused: Focused::NoAnswer,
    };
    // Safety: creates an element that stands for the whole system.
    let system = unsafe { AXUIElement::new_system_wide() };
    // Safety: on this element the call sets the timeout of the whole process.
    unsafe { system.set_messaging_timeout(ANSWER_TIMEOUT_SECS) };

    let Some(pid) = pid_in_front(&system) else {
        return facts;
    };
    // Safety: any pid is accepted, and a bad one only makes the calls fail.
    let app = unsafe { AXUIElement::new_application(pid) };
    let engine = engine_of(pid);
    facts.web_based = engine.is_some();
    if engine == Some(Engine::Electron) {
        wake_electron(&app);
    }
    facts.focused = match attribute(&app, "AXFocusedUIElement") {
        Ok(Some(focused)) => match focused.downcast::<AXUIElement>() {
            Ok(element) => Focused::Element(describe(&element)),
            Err(_) => Focused::NoAnswer,
        },
        Ok(None) => Focused::Nothing,
        Err(_) => Focused::NoAnswer,
    };
    facts
}

fn pid_in_front(system: &AXUIElement) -> Option<i32> {
    if let Ok(Some(app)) = attribute(system, "AXFocusedApplication")
        && let Ok(app) = app.downcast::<AXUIElement>()
    {
        let mut pid = 0;
        // Safety: `pid` is valid for writes.
        if unsafe { app.pid(NonNull::from(&mut pid)) } == AXError::Success {
            return Some(pid);
        }
    }
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    Some(app.processIdentifier())
}

fn describe(element: &AXUIElement) -> Element {
    Element {
        role: text(element, "AXRole"),
        subrole: text(element, "AXSubrole"),
        editable: is_settable(element, "AXValue"),
        has_selection: matches!(attribute(element, "AXSelectedTextRange"), Ok(Some(_))),
    }
}

/// `Ok(None)` means that the app answered and there is no value.
fn attribute(element: &AXUIElement, name: &str) -> Result<Option<CFRetained<CFType>>, AXError> {
    let mut value: *const CFType = ptr::null();
    // Safety: `value` is valid for writes, and on success we own what it
    // points to.
    let error = unsafe {
        element.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value))
    };
    match error {
        AXError::Success => Ok(NonNull::new(value.cast_mut())
            // Safety: a "copy" function hands over one reference.
            .map(|value| unsafe { CFRetained::from_raw(value) })),
        AXError::NoValue => Ok(None),
        error => Err(error),
    }
}

fn text(element: &AXUIElement, name: &str) -> String {
    attribute(element, name)
        .ok()
        .flatten()
        .and_then(|value| value.downcast::<CFString>().ok())
        .map(|value| value.to_string())
        .unwrap_or_default()
}

fn is_settable(element: &AXUIElement, name: &str) -> bool {
    let mut settable = 0;
    // Safety: `settable` is valid for writes.
    let error = unsafe {
        element.is_attribute_settable(&CFString::from_str(name), NonNull::from(&mut settable))
    };
    error == AXError::Success && settable != 0
}

/// Asks an Electron app to build its accessibility tree.
///
/// The tree takes a moment, so it is the check at the start of the speech that
/// prepares the one at the end.
/// See <https://www.electronjs.org/docs/latest/tutorial/accessibility>.
fn wake_electron(app: &AXUIElement) {
    // Safety: the attribute takes a boolean.
    let error = unsafe {
        app.set_attribute_value(
            &CFString::from_static_str("AXManualAccessibility"),
            CFBoolean::new(true),
        )
    };
    log::debug!("focus: AXManualAccessibility answered {error:?}");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Engine {
    Electron,
    Chromium,
}

fn engine_of(pid: i32) -> Option<Engine> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    let bundle = app.bundleURL()?.path()?.to_string();
    engine_in(Path::new(&bundle))
}

/// Both ship a helper app for the renderer, in different places.
fn engine_in(bundle: &Path) -> Option<Engine> {
    let frameworks = bundle.join("Contents/Frameworks");
    if frameworks.join("Electron Framework.framework").exists() {
        return Some(Engine::Electron);
    }
    let is_chromium = std::fs::read_dir(frameworks).ok()?.flatten().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .ends_with(" Framework.framework")
            && has_renderer(&entry.path().join("Versions/Current/Helpers"))
    });
    is_chromium.then_some(Engine::Chromium)
}

fn has_renderer(helpers: &Path) -> bool {
    std::fs::read_dir(helpers).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .ends_with("Helper (Renderer).app")
        })
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    struct Bundle(PathBuf);

    impl Bundle {
        fn with(name: &str, folder: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("talkmeter-{}-{name}", std::process::id()));
            fs::create_dir_all(root.join("Contents/Frameworks").join(folder)).unwrap();
            Self(root)
        }
    }

    impl Drop for Bundle {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn tells_electron_chromium_and_native_apps_apart() {
        let electron = Bundle::with("electron", "Electron Framework.framework");
        assert_eq!(engine_in(&electron.0), Some(Engine::Electron));

        let chromium = Bundle::with(
            "chromium",
            "Some Framework.framework/Versions/Current/Helpers/Some Helper (Renderer).app",
        );
        assert_eq!(engine_in(&chromium.0), Some(Engine::Chromium));

        let native = Bundle::with("native", "Sparkle.framework");
        assert_eq!(engine_in(&native.0), None);
        assert_eq!(engine_in(Path::new("/nonexistent")), None);
    }
}
