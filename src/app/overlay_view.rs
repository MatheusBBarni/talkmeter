//! Draws one state of the floating window.

use std::{rc::Rc, sync::Arc, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, FontFeatures, FontWeight, Pixels, Role,
    SharedString, Size, Stateful, Window, div, prelude::*, pulsating_between, px, relative, size,
};

use super::{
    content::{Content, Meter, Tone},
    strings,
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
        // One failure takes one answer: a double click must not pay twice.
        if !self.waiting {
            self.waiting = true;
            (self.on_command)(command);
            cx.notify();
        }
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        command: Command,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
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
            .when(content.can_try_again, |root| {
                root.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(self.button(
                            "try-again",
                            strings::TRY_AGAIN,
                            Command::TryAgain,
                            &theme,
                            cx,
                        ))
                        .child(self.button(
                            "dismiss",
                            strings::DISMISS,
                            Command::Dismiss,
                            &theme,
                            cx,
                        )),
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

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;
    use crate::core::{
        cost::Cost,
        overlay::{FailureKind, FieldStatus, ListenMode},
    };

    const FAILED: Overlay = Overlay::Failed {
        kind: FailureKind::Offline,
    };

    struct Shown<'a> {
        view: gpui::Entity<OverlayView>,
        sent: Rc<RefCell<Vec<Command>>>,
        cx: &'a mut VisualTestContext,
    }

    impl Shown<'_> {
        fn click(&mut self, id: &'static str) {
            let button = self.cx.debug_bounds(id).expect("the button is there");
            self.cx.simulate_click(button.center(), Modifiers::none());
        }

        fn show(&mut self, overlay: Overlay) {
            self.view.update(self.cx, |view, cx| view.show(overlay, cx));
            self.cx.run_until_parked();
        }
    }

    fn open(overlay: Overlay, cx: &mut TestAppContext) -> Shown<'_> {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let on_command: OnCommand = {
            let sent = sent.clone();
            Rc::new(move |command| sent.borrow_mut().push(command))
        };
        let (view, cx) = cx.add_window_view(|_, _| OverlayView::new(overlay, on_command));
        cx.simulate_resize(SIZE);
        Shown { view, sent, cx }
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
        shown.click("dismiss");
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
    fn dismiss_asks_the_core_to_drop_the_audio(cx: &mut TestAppContext) {
        let mut shown = open(FAILED, cx);
        shown.click("dismiss");
        assert_eq!(*shown.sent.borrow(), [Command::Dismiss]);
    }

    #[gpui::test]
    fn only_a_failure_has_buttons(cx: &mut TestAppContext) {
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
        ] {
            shown.show(overlay.clone());
            assert!(shown.cx.debug_bounds("title").is_some(), "{overlay:?}");
            assert!(shown.cx.debug_bounds("try-again").is_none(), "{overlay:?}");
            assert!(shown.cx.debug_bounds("dismiss").is_none(), "{overlay:?}");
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
        let shown = open(FAILED, cx);
        let window = shown.cx.debug_bounds("overlay").unwrap();
        assert_eq!(window.size, SIZE);
        for id in ["title", "try-again", "dismiss"] {
            let bounds = shown.cx.debug_bounds(id).unwrap();
            assert!(bounds.is_contained_within(&window), "{id}: {bounds:?}");
        }
    }
}
