//! Everything the user sees and touches, in GPUI.

pub mod content;
pub mod overlay_view;
pub mod overlay_window;
pub mod panel;
pub mod strings;
pub mod theme;

use std::{rc::Rc, time::Duration};

use futures::Stream;
use gpui::{App, QuitMode, WindowingRequest};
use objc2::MainThreadMarker;

use crate::{core::overlay::Overlay, session::Command};
use overlay_window::OverlayWindow;
use panel::KeyboardOwner;

/// Runs the interface on the main thread, until `overlays` ends.
///
/// `on_command` receives what the user asks for by clicking. It runs on the
/// UI thread, so it must only hand the command over.
///
/// `guard` is dropped when the app quits. AppKit ends the process without
/// coming back here, so a local variable in `main` would never be dropped.
pub fn run(
    overlays: impl Stream<Item = Overlay> + Unpin + 'static,
    on_command: impl Fn(Command) + 'static,
    guard: impl Sized + 'static,
) {
    start(overlays, on_command, |cx| {
        let mut guard = Some(guard);
        cx.on_app_quit(move |_| {
            guard.take();
            std::future::ready(())
        })
        .detach();
    });
}

/// Like [`run`], and tells `probe` every second who has the keyboard while
/// the floating window is open. It is how we prove that the window does not
/// take the focus.
pub fn run_with_probe(
    overlays: impl Stream<Item = Overlay> + Unpin + 'static,
    on_command: impl Fn(Command) + 'static,
    probe: impl Fn(KeyboardOwner) + 'static,
) {
    start(overlays, on_command, |cx| {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                cx.update(|cx| {
                    for window in cx.windows() {
                        let owner = window.update(cx, |_, window, _| panel::keyboard_owner(window));
                        if let Ok(Ok(owner)) = owner {
                            probe(owner);
                        }
                    }
                });
            }
        })
        .detach();
    });
}

fn start(
    overlays: impl Stream<Item = Overlay> + Unpin + 'static,
    on_command: impl Fn(Command) + 'static,
    setup: impl FnOnce(&mut App) + 'static,
) {
    gpui_platform::application()
        // On macOS this is `ActivationPolicy::Accessory` from the very start:
        // no icon in the Dock, no menu bar, and windows still work.
        .with_windowing(WindowingRequest::Headless)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            let main_thread = MainThreadMarker::new().expect("GPUI runs on the main thread");
            if let Err(error) = panel::keep_popups_away_from_the_keyboard(main_thread) {
                // `show_without_focus` checks each window again and keeps it hidden.
                log::error!("the floating window will not appear: {error}");
            }
            setup(cx);
            let window = OverlayWindow::new(Rc::new(on_command));
            cx.spawn(async move |cx| {
                window.follow(overlays, cx).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
