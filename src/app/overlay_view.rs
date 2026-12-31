//! Draws one state of the floating window.

use std::{rc::Rc, sync::Arc, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, FontFeatures, FontWeight, Pixels, Role,
    SharedString, Size, Stateful, Window, div, prelude::*, pulsating_between, px, relative, size,
};

use super::{
    content::{Button, Content, Meter, Tone},
    theme::Theme,
};
use crate::{core::overlay::Overlay, session::Command};

/// Size of the window in every state, so it never jumps while it is open.
pub const SIZE: Size<Pixels> = size(px(340.), px(84.));

pub const SIDE_PADDING: Pixels = px(16.);
/// Between the text and the buttons.
pub const GAP: Pixels = px(12.);
pub const BUTTON_PADDING: Pixels = px(12.);
/// Space the dot takes, so that the details line up with the title.
pub const TITLE_INDENT: Pixels = px(16.);
/// Level bar and timer together.
pub const METER_WIDTH: Pixels = px(108.);
pub const TITLE_FONT_SIZE: Pixels = px(14.);
pub const DETAIL_FONT_SIZE: Pixels = px(12.);

pub type OnCommand = Rc<dyn Fn(Command)>;

pub struct OverlayView {
    overlay: Overlay,
    /// A button was pressed and the core did not answer yet.
    waiting: bool,
    theme: Option<Theme>,
    on_command: OnCommand,
}

impl OverlayView {
    pub fn new(overlay: Overlay, on_command: OnCommand) -> Self {
        Self {
            overlay,
            waiting: false,
            theme: None,
            on_command,
        }
    }

    /// Ignores the appearance of the system. Captures use it.
    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn show(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        self.overlay = overlay;
        self.waiting = false;
        cx.notify();
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.waiting {
            return;
        }
        self.waiting = match command {
            // One failure takes one answer: a double click must not pay twice.
            Command::TryAgain | Command::Dismiss => true,
            // Nothing is lost by asking twice, and the message may stay.
            Command::OpenSettings
            | Command::OpenAccessibilitySettings
            | Command::ShowStatus
            | Command::PointerOver(_) => false,
        };
        (self.on_command)(command);
        cx.notify();
    }

    fn button(&self, button: Button, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let Button { id, label, command } = button;
        div()
            .id(id)
            .debug_selector(|| id.into())
            .role(Role::Button)
            .aria_label(label)
            .flex()
            .items_center()
            .justify_center()
            .h(px(26.))
            .px(BUTTON_PADDING)
            .rounded(px(7.))
            .bg(theme.button)
            .text_size(DETAIL_FONT_SIZE)
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .map(|button| {
                if self.waiting {
                    button.opacity(0.5)
                } else {
                    button
                        .hover(|style| style.bg(theme.button_hover))
                        .active(|style| style.bg(theme.button_pressed))
                }
            })
            .on_click(cx.listener(move |view, _, _, cx| view.send(command, cx)))
            .child(label)
    }
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme.unwrap_or_else(|| Theme::of(window.appearance()));
        let root = div().size_full().bg(theme.background);
        let Some(content) = Content::of(&self.overlay) else {
            return root.into_any_element();
        };

        root.id("overlay")
            .debug_selector(|| "overlay".into())
            .role(Role::Status)
            .aria_label(content.spoken())
            .flex()
            .items_center()
            .gap(GAP)
            .px(SIDE_PADDING)
            // The core keeps a message with a button while the pointer is here.
            .on_hover(cx.listener(|view, over, _, _| {
                (view.on_command)(Command::PointerOver(*over));
            }))
            .text_color(theme.text)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(title_row(&content, &theme))
                    .children(content.details.iter().map(|line| detail(line, &theme))),
            )
            .when(!content.buttons.is_empty(), |root| {
                root.child(
                    div().flex_none().flex().flex_col().gap(px(6.)).children(
                        content
                            .buttons
                            .iter()
                            .map(|button| self.button(*button, &theme, cx)),
                    ),
                )
            })
            .into_any_element()
    }
}

fn title_row(content: &Content, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(20.))
        .child(
            div()
                .flex_none()
                .w(TITLE_INDENT)
                .child(dot(content.tone, theme)),
        )
        .child(
            div()
                .debug_selector(|| "title".into())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(TITLE_FONT_SIZE)
                .font_weight(FontWeight::SEMIBOLD)
                .child(content.title),
        )
        .children(content.meter.as_ref().map(|shown| meter(shown, theme)))
}

fn dot(tone: Tone, theme: &Theme) -> AnyElement {
    let dot = div().size(px(8.)).rounded_full().bg(theme.tone(tone));
    if tone != Tone::Working {
        return dot.into_any_element();
    }
    let mut pulse = Animation::new(Duration::from_millis(1200))
        .repeat()
        .with_easing(pulsating_between(0.35, 1.));
    pulse.max_fps = Some(20.);
    dot.with_animation("working", pulse, |dot, opacity| dot.opacity(opacity))
        .into_any_element()
}

fn meter(meter: &Meter, theme: &Theme) -> Div {
    div()
        .flex_none()
        .w(METER_WIDTH)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .debug_selector(|| "level-track".into())
                .w(px(64.))
                .h(px(6.))
                .rounded_full()
                .overflow_hidden()
                .bg(theme.track)
                .child(
                    div()
                        .debug_selector(|| "level".into())
                        .h_full()
                        .w(relative(meter.level))
                        .rounded_full()
                        .bg(theme.tone(Tone::Recording)),
                ),
        )
        .child(
            // Wide enough for "10:00", the longest recording, so the meter stays put.
            div()
                .w(px(44.))
                .flex()
                .justify_end()
                .text_size(px(13.))
                // Digits of equal width, so the time does not shake as it counts.
                .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
                .child(SharedString::from(meter.elapsed.clone())),
        )
}

fn detail(line: &str, theme: &Theme) -> Div {
    div()
        .pl(TITLE_INDENT)
        .truncate()
        .text_size(DETAIL_FONT_SIZE)
        .line_height(px(16.))
        .text_color(theme.muted_text)
        .child(SharedString::from(line.to_owned()))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, Point, TestAppContext, VisualTestContext, point};

    use super::*;
    use crate::core::{
        cost::Cost,
        overlay::{FailureKind, FieldStatus, ListenMode, Shortcut},
    };

    const READY: Overlay = Overlay::Ready {
        shortcut: Shortcut {
            control: false,
            option: true,
            shift: false,
            command: true,
        },
    };
    const FAILED: Overlay = Overlay::Failed {
        kind: FailureKind::Offline,
        can_try_again: true,
    };

    struct Shown<'a> {
        view: gpui::Entity<OverlayView>,
        sent: Rc<RefCell<Vec<Command>>>,
        /// Whether the pointer is over the window, each time it changes.
        pointer: Rc<RefCell<Vec<bool>>>,
        cx: &'a mut VisualTestContext,
    }

    impl Shown<'_> {
        fn click(&mut self, id: &'static str) {
            let button = self.cx.debug_bounds(id).expect("the button is there");
            self.cx.simulate_click(button.center(), Modifiers::none());
        }

        fn point_at(&mut self, position: Point<Pixels>) {
            self.cx
                .simulate_mouse_move(position, None, Modifiers::none());
            self.cx.run_until_parked();
        }

        fn show(&mut self, overlay: Overlay) {
            self.view.update(self.cx, |view, cx| view.show(overlay, cx));
            self.cx.run_until_parked();
        }
    }

    fn open(overlay: Overlay, cx: &mut TestAppContext) -> Shown<'_> {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let pointer = Rc::new(RefCell::new(Vec::new()));
        let on_command: OnCommand = {
            let (sent, pointer) = (sent.clone(), pointer.clone());
            Rc::new(move |command| match command {
                Command::PointerOver(over) => pointer.borrow_mut().push(over),
                command => sent.borrow_mut().push(command),
            })
        };
        let (view, cx) = cx.add_window_view(|_, _| OverlayView::new(overlay, on_command));
        cx.simulate_resize(SIZE);
        Shown {
            view,
            sent,
            pointer,
            cx,
        }
    }

    fn listening(level: f32) -> Overlay {
        Overlay::Listening {
            mode: ListenMode::Hold,
            elapsed: Duration::from_secs(1),
            level,
            field: FieldStatus::Active,
        }
    }

    #[gpui::test]
    fn try_again_asks_the_core_once_even_with_a_double_click(cx: &mut TestAppContext) {
        let mut shown = open(FAILED, cx);
        shown.click("try-again");
        shown.click("try-again");
        shown.click("erase");
        assert_eq!(*shown.sent.borrow(), [Command::TryAgain]);

        shown.show(FAILED);
        shown.click("try-again");
        assert_eq!(
            *shown.sent.borrow(),
            [Command::TryAgain, Command::TryAgain],
            "a new failure can be tried again"
        );
    }

    #[gpui::test]
    fn erase_asks_the_core_to_drop_the_phrase(cx: &mut TestAppContext) {
        let mut shown = open(FAILED, cx);
        shown.click("erase");
        assert_eq!(*shown.sent.borrow(), [Command::Dismiss]);
    }

    #[gpui::test]
    fn the_way_to_the_permission_can_be_used_again(cx: &mut TestAppContext) {
        let mut shown = open(Overlay::NeedsAccessibility, cx);
        shown.click("open-accessibility");
        shown.click("open-accessibility");
        assert_eq!(
            *shown.sent.borrow(),
            [Command::OpenAccessibilitySettings; 2],
            "the user may close System Settings and come back"
        );
    }

    #[gpui::test]
    fn ready_opens_the_settings(cx: &mut TestAppContext) {
        let mut shown = open(READY, cx);
        shown.click("open-settings");
        assert_eq!(*shown.sent.borrow(), [Command::OpenSettings]);
    }

    #[gpui::test]
    fn opening_the_settings_after_a_failure_leaves_the_buttons_working(cx: &mut TestAppContext) {
        let mut shown = open(
            Overlay::Failed {
                kind: FailureKind::InvalidApiKey,
                can_try_again: false,
            },
            cx,
        );
        assert!(shown.cx.debug_bounds("try-again").is_none());
        shown.click("open-settings");
        shown.click("open-settings");
        shown.click("erase");
        assert_eq!(
            *shown.sent.borrow(),
            [
                Command::OpenSettings,
                Command::OpenSettings,
                Command::Dismiss
            ]
        );
    }

    #[gpui::test]
    fn the_core_knows_when_the_pointer_comes_and_goes(cx: &mut TestAppContext) {
        let mut shown = open(Overlay::NeedsAccessibility, cx);
        let window = shown.cx.debug_bounds("overlay").unwrap();
        let outside = window.bottom_right() + point(px(50.), px(50.));
        shown.point_at(outside);
        shown.pointer.borrow_mut().clear();

        shown.point_at(window.center());
        assert_eq!(*shown.pointer.borrow(), [true]);
        shown.show(READY);
        let button = shown.cx.debug_bounds("open-settings").unwrap();
        shown.point_at(button.center());
        assert_eq!(
            *shown.pointer.borrow(),
            [true],
            "the next message and its button are the same window"
        );
        shown.point_at(outside);
        assert_eq!(*shown.pointer.borrow(), [true, false]);
        assert_eq!(*shown.sent.borrow(), [], "pointing asks for nothing");
    }

    #[gpui::test]
    fn only_a_failure_offers_to_try_again_or_erase(cx: &mut TestAppContext) {
        let mut shown = open(FAILED, cx);
        assert!(shown.cx.debug_bounds("try-again").is_some());
        let cost = Cost::Exact(1.);
        for overlay in [
            listening(0.5),
            Overlay::Transcribing {
                shortcut_ignored: true,
            },
            Overlay::Pasted { cost, today: None },
            Overlay::Copied { cost, today: None },
            Overlay::NothingRecognized { cost },
            READY,
            Overlay::NeedsAccessibility,
            Overlay::ShortcutFailed,
        ] {
            shown.show(overlay.clone());
            assert!(shown.cx.debug_bounds("title").is_some(), "{overlay:?}");
            assert!(shown.cx.debug_bounds("try-again").is_none(), "{overlay:?}");
            assert!(shown.cx.debug_bounds("erase").is_none(), "{overlay:?}");
        }
    }

    #[gpui::test]
    fn the_meter_follows_the_level(cx: &mut TestAppContext) {
        let mut shown = open(listening(0.), cx);
        for (level, share) in [(0., 0.), (0.25, 0.25), (1., 1.), (7., 1.)] {
            shown.show(listening(level));
            let track = shown.cx.debug_bounds("level-track").unwrap();
            let filled = shown.cx.debug_bounds("level").unwrap();
            assert_eq!(filled.size.width, track.size.width * share);
        }
    }

    #[gpui::test]
    fn everything_stays_inside_the_window(cx: &mut TestAppContext) {
        let mut shown = open(FAILED, cx);
        for (overlay, ids) in [
            (FAILED, &["title", "try-again", "erase"][..]),
            (READY, &["title", "open-settings"][..]),
            (
                Overlay::NeedsAccessibility,
                &["title", "open-accessibility"][..],
            ),
        ] {
            shown.show(overlay);
            let window = shown.cx.debug_bounds("overlay").unwrap();
            assert_eq!(window.size, SIZE);
            for id in ids {
                let bounds = shown.cx.debug_bounds(id).unwrap();
                assert!(bounds.is_contained_within(&window), "{id}: {bounds:?}");
            }
        }
    }
}
