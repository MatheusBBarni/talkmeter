//! Walks the floating window through every state, with no microphone, no
//! network, no shortcut and nothing pasted.
//!
//! ```sh
//! cargo run --example overlay_demo            # every state, once
//! cargo run --example overlay_demo -- failed  # stays on the failure, to try the clicks
//! ```
//!
//! Every second it prints which app has the keyboard. Our window must never
//! have it, before or after a click.

use std::{
    f32::consts::PI,
    time::{Duration, Instant},
};

use futures::channel::mpsc::{UnboundedSender, unbounded};
use talkmeter::{
    app::{self, panel::KeyboardOwner},
    core::{
        cost::Cost,
        overlay::{FailureKind, FieldStatus, ListenMode, Overlay, Shortcut},
    },
    session::Command,
};

const FAILED: Overlay = Overlay::Failed {
    kind: FailureKind::Offline,
    can_try_again: true,
};

fn main() {
    env_logger::init();
    let only_the_failure = std::env::args().nth(1).as_deref() == Some("failed");
    let (overlays, receiver) = unbounded();
    let (commands, clicked) = std::sync::mpsc::channel();

    std::thread::spawn(move || {
        if only_the_failure {
            println!("Click the buttons. \"Erase audio\" ends the demo.");
            show(&overlays, FAILED, Duration::ZERO);
            while let Ok(command) = clicked.recv() {
                println!("asked: {command:?}");
                match command {
                    Command::Dismiss => break,
                    Command::TryAgain => {
                        show(&overlays, transcribing(false), Duration::from_secs(1));
                        show(&overlays, FAILED, Duration::ZERO);
                    }
                    _ => {}
                }
            }
        } else {
            every_state(&overlays);
        }
        // Dropping the sender ends the app.
    });

    app::run_with_probe(
        receiver,
        move |command| {
            // An error means that the demo is already over.
            let _ = commands.send(command);
        },
        |KeyboardOwner {
             front_app,
             is_our_window,
         }| {
            println!(
                "keyboard: {} | our window has it: {}",
                front_app.as_deref().unwrap_or("unknown app"),
                if is_our_window {
                    "YES, THIS IS A BUG"
                } else {
                    "no"
                }
            );
        },
    );
}

fn every_state(overlays: &UnboundedSender<Overlay>) {
    const STAY: Duration = Duration::from_secs(3);
    let shortcut = Shortcut {
        control: false,
        option: true,
        shift: false,
        command: true,
    };
    for overlay in [
        Overlay::NeedsAccessibility,
        Overlay::ShortcutFailed,
        Overlay::Ready { shortcut },
    ] {
        show(overlays, overlay, STAY);
    }
    for (mode, field) in [
        (ListenMode::Hold, FieldStatus::Active),
        (ListenMode::HandsFree, FieldStatus::Inactive),
        (ListenMode::Hold, FieldStatus::Uncertain),
    ] {
        listen(overlays, mode, field);
    }
    show(overlays, transcribing(false), STAY);
    show(overlays, transcribing(true), STAY);
    for (cost, today) in [
        (Cost::Exact(12.), Some(Cost::Exact(34.))),
        (Cost::Approximate(12.), Some(Cost::Approximate(34.))),
        (
            Cost::Estimated(1_234_567.),
            Some(Cost::Estimated(12_345_678.)),
        ),
        (Cost::Unknown, Some(Cost::Unknown)),
        (Cost::Free, None),
    ] {
        show(overlays, Overlay::Pasted { cost, today }, STAY);
    }
    // A pause with no window, as between two phrases.
    show(overlays, Overlay::Hidden, Duration::from_secs(1));
    let cost = Cost::Estimated(12.);
    let today = Some(Cost::Estimated(34.));
    show(overlays, Overlay::Copied { cost, today }, STAY);
    show(overlays, Overlay::NothingRecognized { cost }, STAY);
    for kind in [
        FailureKind::InvalidApiKey,
        FailureKind::MissingPermission,
        FailureKind::OutOfCredits,
        FailureKind::RateLimited,
        FailureKind::Offline,
        FailureKind::TimedOut,
        FailureKind::NotDelivered,
        FailureKind::Other,
    ] {
        let can_try_again = !matches!(
            kind,
            FailureKind::InvalidApiKey | FailureKind::MissingPermission
        );
        show(
            overlays,
            Overlay::Failed {
                kind,
                can_try_again,
            },
            STAY,
        );
    }
}

fn listen(overlays: &UnboundedSender<Overlay>, mode: ListenMode, field: FieldStatus) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(4) {
        let elapsed = start.elapsed();
        let level = (elapsed.as_secs_f32() * PI).sin().abs();
        let state = Overlay::Listening {
            mode,
            elapsed,
            level,
            field,
        };
        show(overlays, state, Duration::from_millis(50));
    }
}

fn transcribing(shortcut_ignored: bool) -> Overlay {
    Overlay::Transcribing { shortcut_ignored }
}

fn show(overlays: &UnboundedSender<Overlay>, overlay: Overlay, stay: Duration) {
    // An error means that the app is closing.
    let _ = overlays.unbounded_send(overlay);
    std::thread::sleep(stay);
}
