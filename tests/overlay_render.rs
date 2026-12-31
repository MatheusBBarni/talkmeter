//! Lays out every state of the floating window with the real system font,
//! without opening a window, and checks that no text is cut.
//!
//! With `TALKMETER_CAPTURES=<folder>` it also draws every state on the GPU
//! and saves one PNG per state and appearance.
//!
//! It has its own `main` because GPUI only creates its macOS platform on the
//! main thread, and the test harness runs tests on other threads.

use std::{path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use gpui::{
    AnyWindowHandle, AppContext, FontWeight, HeadlessAppContext, Pixels, SharedString, TextRun,
    font, px,
};
use talkmeter::{
    app::{
        content::Content,
        overlay_view::{self, OverlayView},
        theme::Theme,
    },
    core::{
        cost::Cost,
        overlay::{FailureKind, FieldStatus, ListenMode, Overlay, Shortcut},
    },
};

fn main() {
    let captures = std::env::var_os("TALKMETER_CAPTURES").map(PathBuf::from);
    let text_system = gpui_platform::current_platform(true).text_system();
    let draws = captures.is_some();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), move || {
        if draws {
            gpui_platform::current_headless_renderer()
        } else {
            Ok(None)
        }
    });

    let states = states();
    for (name, overlay) in &states {
        let window = open(&mut cx, overlay, Theme::light());
        check_that_text_fits(&mut cx, window, name, overlay);
    }
    println!("no text is cut in {} states", states.len());

    let Some(folder) = captures else { return };
    std::fs::create_dir_all(&folder).expect("the folder for the captures can be created");
    for (name, overlay) in &states {
        for (appearance, theme) in [("light", Theme::light()), ("dark", Theme::dark())] {
            let window = open(&mut cx, overlay, theme);
            let image = cx.capture_screenshot(window).expect("the state is drawn");
            assert!(
                image.pixels().any(|pixel| pixel != image.get_pixel(0, 0)),
                "{name} in {appearance} is blank"
            );
            let file = folder.join(format!("{name}-{appearance}.png"));
            image.save(&file).expect("the capture is saved");
        }
    }
    println!("saved {} captures", states.len() * 2);
}

fn open(cx: &mut HeadlessAppContext, overlay: &Overlay, theme: Theme) -> AnyWindowHandle {
    let overlay = overlay.clone();
    let window = cx
        .open_window(overlay_view::SIZE, |_, cx| {
            cx.new(|_| OverlayView::new(overlay, Rc::new(|_| {})).with_theme(theme))
        })
        .expect("a window with no screen opens");
    cx.run_until_parked();
    window.into()
}

fn check_that_text_fits(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    name: &str,
    overlay: &Overlay,
) {
    let content = Content::of(overlay).expect("the state is visible");
    let mut lines = vec![(
        content.title.to_owned(),
        overlay_view::TITLE_FONT_SIZE,
        FontWeight::SEMIBOLD,
    )];
    lines.extend(content.details.iter().map(|line| {
        (
            line.clone(),
            overlay_view::DETAIL_FONT_SIZE,
            FontWeight::NORMAL,
        )
    }));
    let (widths, widest_button) = cx
        .update_window(window, |_, window, _| {
            let measure = |text: &str, size: Pixels, weight| {
                let mut font = font(".SystemUIFont");
                font.weight = weight;
                let run = TextRun {
                    len: text.len(),
                    font,
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window
                    .text_system()
                    .shape_line(SharedString::from(text.to_owned()), size, &[run], None)
                    .width()
            };
            let widths: Vec<_> = lines
                .iter()
                .map(|(text, size, weight)| (text.clone(), measure(text, *size, *weight)))
                .collect();
            let widest_button = content
                .buttons
                .iter()
                .map(|button| {
                    measure(
                        button.label,
                        overlay_view::DETAIL_FONT_SIZE,
                        FontWeight::MEDIUM,
                    )
                })
                .reduce(Pixels::max);
            (widths, widest_button)
        })
        .expect("the window is open");

    let mut room = overlay_view::SIZE.width - overlay_view::SIDE_PADDING * 2.;
    if let Some(widest) = widest_button {
        room -= widest + overlay_view::BUTTON_PADDING * 2. + overlay_view::GAP;
    }
    room -= overlay_view::TITLE_INDENT;
    for (index, (text, width)) in widths.into_iter().enumerate() {
        let is_title = index == 0;
        let room = match content.meter {
            Some(_) if is_title => room - overlay_view::METER_WIDTH,
            _ => room,
        };
        assert!(width > px(0.), "{name}: the font measures nothing");
        assert!(
            width <= room,
            "{name}: \"{text}\" needs {width} and has {room}"
        );
    }
}

/// Every state, with the longest text each one can have.
fn states() -> Vec<(&'static str, Overlay)> {
    let listening = |mode, seconds, level, field| Overlay::Listening {
        mode,
        elapsed: Duration::from_secs(seconds),
        level,
        field,
    };
    let failed = |kind| Overlay::Failed {
        kind,
        can_try_again: true,
    };
    let failed_for_good = |kind| Overlay::Failed {
        kind,
        can_try_again: false,
    };
    let huge = Some(Cost::Estimated(12_345_678.));
    let ready = |control, shift| Overlay::Ready {
        shortcut: Shortcut {
            control,
            option: true,
            shift,
            command: true,
        },
    };
    vec![
        ("ready", ready(false, false)),
        ("ready-longest-shortcut", ready(true, true)),
        ("needs-accessibility", Overlay::NeedsAccessibility),
        ("shortcut-failed", Overlay::ShortcutFailed),
        (
            "listening-hold",
            listening(ListenMode::Hold, 7, 0.6, FieldStatus::Active),
        ),
        (
            "listening-hands-free-no-field",
            listening(ListenMode::HandsFree, 599, 1., FieldStatus::Inactive),
        ),
        (
            "listening-uncertain-silent",
            listening(ListenMode::HandsFree, 0, 0., FieldStatus::Uncertain),
        ),
        (
            "transcribing",
            Overlay::Transcribing {
                shortcut_ignored: false,
            },
        ),
        (
            "transcribing-shortcut-ignored",
            Overlay::Transcribing {
                shortcut_ignored: true,
            },
        ),
        (
            "pasted-exact",
            Overlay::Pasted {
                cost: Cost::Exact(12.),
                today: Some(Cost::Exact(34.)),
            },
        ),
        (
            "pasted-approximate-huge",
            Overlay::Pasted {
                cost: Cost::Approximate(1_234_567.89),
                today: huge,
            },
        ),
        (
            "pasted-unknown",
            Overlay::Pasted {
                cost: Cost::Unknown,
                today: Some(Cost::Unknown),
            },
        ),
        (
            "pasted-free-no-total",
            Overlay::Pasted {
                cost: Cost::Free,
                today: None,
            },
        ),
        (
            "copied-estimated",
            Overlay::Copied {
                cost: Cost::Estimated(12.),
                today: Some(Cost::Estimated(34.)),
            },
        ),
        (
            "nothing-recognized",
            Overlay::NothingRecognized {
                cost: Cost::Estimated(1.),
            },
        ),
        ("failed-invalid-key", failed(FailureKind::InvalidApiKey)),
        ("failed-permission", failed(FailureKind::MissingPermission)),
        (
            "failed-invalid-key-settings",
            failed_for_good(FailureKind::InvalidApiKey),
        ),
        (
            "failed-permission-settings",
            failed_for_good(FailureKind::MissingPermission),
        ),
        ("failed-out-of-credits", failed(FailureKind::OutOfCredits)),
        ("failed-rate-limited", failed(FailureKind::RateLimited)),
        ("failed-offline", failed(FailureKind::Offline)),
        ("failed-timed-out", failed(FailureKind::TimedOut)),
        ("failed-not-delivered", failed(FailureKind::NotDelivered)),
        ("failed-other", failed(FailureKind::Other)),
    ]
}
