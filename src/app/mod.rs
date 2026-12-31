//! Everything the user sees and touches, in GPUI.

pub mod api_key_form;
pub mod content;
pub mod control;
pub mod only_copy;
pub mod overlay_view;
pub mod overlay_window;
pub mod panel;
pub mod secret_field;
pub mod settings_window;
pub mod strings;
pub mod theme;

use std::{rc::Rc, time::Duration};

use futures::{Stream, StreamExt};
use gpui::{App, QuitMode, WindowingRequest};
use objc2::MainThreadMarker;

use crate::{
    core::overlay::Overlay,
    session::{Command, KeyProblem, Session},
};
use api_key_form::Reason;
use overlay_view::OnCommand;
use overlay_window::OverlayWindow;
use panel::KeyboardOwner;
use settings_window::Settings;

/// Runs the interface on the main thread, until the session ends.
pub fn run(session: Session) {
    let Session {
        overlays,
        settings: asked,
        keys,
        commands,
        guard,
    } = session;
    let on_command = move |command| commands.send(command);
    start(overlays, on_command, move |cx| {
        settings_window::bind_keys(cx);
        let reasons = asked.map(|problem| match problem {
            None => Reason::Settings,
            Some(KeyProblem::Missing) => Reason::KeyMissing,
            Some(KeyProblem::Rejected) => Reason::KeyRejected,
        });
        let settings = Settings::new(keys);
        cx.spawn(async move |cx| settings.follow(reasons, cx).await)
            .detach();

        // AppKit ends the process without coming back to `main`, so a local
        // variable over there would never be dropped.
        let mut guard = Some(guard);
        cx.on_app_quit(move |_| {
            guard.take();
            std::future::ready(())
        })
        .detach();
    });
}

/// Runs only the floating window, and tells `probe` every second who has the
/// keyboard while it is open. It is how we prove that it takes no focus.
///
/// `on_command` receives what the user asks for by clicking. It runs on the
/// UI thread, so it must only hand the command over.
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
    let on_command: OnCommand = Rc::new(on_command);
    let application = gpui_platform::application()
        // On macOS this is `ActivationPolicy::Accessory` from the very start:
        // no icon in the Dock, no menu bar, and windows still work.
        .with_windowing(WindowingRequest::Headless)
        .with_quit_mode(QuitMode::Explicit);
    // Opening the app again is the only way to ask if it is running. GPUI 0.3.0
    // stays silent while a window of ours is on screen, and that one answers.
    application.on_reopen({
        let on_command = on_command.clone();
        move |_| on_command(Command::ShowStatus)
    });
    application.run(move |cx| {
        let main_thread = MainThreadMarker::new().expect("GPUI runs on the main thread");
        if let Err(error) = panel::keep_popups_away_from_the_keyboard(main_thread) {
            // `show_without_focus` checks each window again and keeps it hidden.
            log::error!("the floating window will not appear: {error}");
        }
        setup(cx);
        let window = OverlayWindow::new(on_command);
        cx.spawn(async move |cx| {
            window.follow(overlays, cx).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
