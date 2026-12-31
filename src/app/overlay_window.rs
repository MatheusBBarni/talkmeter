//! Opens, updates and closes the floating window as the core asks.
//!
//! The window only exists while there is something to show. It holds no rule
//! about time: the core says when it goes away.

use futures::{FutureExt, Stream, StreamExt};
use gpui::{
    AppContext, AsyncApp, Bounds, Pixels, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    point, px,
};

use super::{
    overlay_view::{OnCommand, OverlayView, SIZE},
    panel,
};
use crate::core::overlay::Overlay;

/// Space between the window and the Dock, or the bottom of the screen.
const MARGIN: Pixels = px(24.);

pub struct OverlayWindow {
    open: Option<WindowHandle<OverlayView>>,
    on_command: OnCommand,
}

impl OverlayWindow {
    pub fn new(on_command: OnCommand) -> Self {
        Self {
            open: None,
            on_command,
        }
    }

    /// Draws every state that arrives, until the stream ends.
    ///
    /// When states pile up only the last one is drawn, so a busy screen never
    /// falls behind the microphone.
    pub async fn follow(
        mut self,
        overlays: impl Stream<Item = Overlay> + Unpin,
        cx: &mut AsyncApp,
    ) {
        let mut overlays = overlays.fuse();
        while let Some(mut overlay) = overlays.next().await {
            while let Some(Some(newer)) = overlays.next().now_or_never() {
                if overlay == Overlay::Hidden {
                    // The next phrase may be on another display.
                    self.close(cx);
                }
                overlay = newer;
            }
            self.show(overlay, cx).await;
        }
        self.close(cx);
    }

    async fn show(&mut self, overlay: Overlay, cx: &mut AsyncApp) {
        if overlay == Overlay::Hidden {
            return self.close(cx);
        }
        if let Some(window) = self.open {
            let updated = window.update(cx, |view, _, cx| view.show(overlay.clone(), cx));
            if updated.is_ok() {
                return;
            }
        }
        self.open = open(overlay, self.on_command.clone(), cx)
            .await
            .inspect_err(|error| log::error!("could not open the floating window: {error:#}"))
            .ok();
    }

    fn close(&mut self, cx: &mut AsyncApp) {
        if let Some(window) = self.open.take() {
            // An error only means that the window is already gone.
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }
}

async fn open(
    overlay: Overlay,
    on_command: OnCommand,
    cx: &mut AsyncApp,
) -> gpui::Result<WindowHandle<OverlayView>> {
    let opening = cx.update(|cx| {
        cx.set_reduce_motion(panel::wants_less_motion());
        let display = panel::display_in_use()
            .and_then(|id| cx.find_display(id))
            .or_else(|| cx.primary_display());
        let mut options = window_options();
        if let Some(display) = display {
            options.window_bounds =
                Some(WindowBounds::Windowed(bounds_in(display.visible_bounds())));
            options.display_id = Some(display.id());
        }
        cx.open_window(options, |_, cx| {
            cx.new(|_| OverlayView::new(overlay, on_command))
        })
    });
    let window = opening.await?;
    if let Err(error) = window.update(cx, |_, window, _| panel::show_without_focus(window))? {
        // It stays hidden: GPUI created it with `show: false`.
        log::error!("the floating window stays hidden: {error}");
    }
    Ok(window)
}

/// Bottom center of the part of the screen that the Dock and the menu bar leave free.
fn bounds_in(visible: Bounds<Pixels>) -> Bounds<Pixels> {
    let left = visible.origin.x + (visible.size.width - SIZE.width) / 2.;
    let top = visible.origin.y + visible.size.height - SIZE.height - MARGIN;
    Bounds::new(point(left, top), SIZE)
}

fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: None,
        // `panel::show_without_focus` puts it on the screen after checking it.
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc, time::Duration};

    use futures::channel::mpsc::{UnboundedSender, unbounded};
    use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext, size};

    use super::*;
    use crate::{
        core::{
            cost::Cost,
            overlay::{FailureKind, FieldStatus, ListenMode, Shortcut},
        },
        session::Command,
    };

    const COPIED: Overlay = Overlay::Copied {
        cost: Cost::Exact(1.),
        today: None,
    };

    fn listening(seconds: u64) -> Overlay {
        Overlay::Listening {
            mode: ListenMode::Hold,
            elapsed: Duration::from_secs(seconds),
            level: 0.5,
            field: FieldStatus::Active,
        }
    }

    fn follow(cx: &mut TestAppContext) -> (UnboundedSender<Overlay>, Rc<RefCell<Vec<Command>>>) {
        let (overlays, receiver) = unbounded();
        let sent = Rc::new(RefCell::new(Vec::new()));
        let on_command: OnCommand = {
            let sent = sent.clone();
            Rc::new(move |command| {
                // The click of a test also moves the pointer.
                if !matches!(command, Command::PointerOver(_)) {
                    sent.borrow_mut().push(command);
                }
            })
        };
        cx.update(|cx| {
            cx.spawn(async move |cx| OverlayWindow::new(on_command).follow(receiver, cx).await)
                .detach();
        });
        (overlays, sent)
    }

    fn has(window: AnyWindowHandle, id: &'static str, cx: &mut TestAppContext) -> bool {
        VisualTestContext::from_window(window, cx)
            .debug_bounds(id)
            .is_some()
    }

    #[gpui::test]
    fn the_window_exists_only_while_there_is_something_to_show(cx: &mut TestAppContext) {
        let (overlays, _) = follow(cx);
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 0);

        overlays.unbounded_send(listening(0)).unwrap();
        cx.run_until_parked();
        let window = cx.windows();
        assert_eq!(window.len(), 1);

        overlays.unbounded_send(COPIED).unwrap();
        cx.run_until_parked();
        assert_eq!(cx.windows(), window, "it is the same window");

        overlays.unbounded_send(Overlay::Hidden).unwrap();
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 0);
    }

    #[gpui::test]
    fn granting_the_permission_changes_the_message_and_not_the_focus(cx: &mut TestAppContext) {
        let (overlays, _) = follow(cx);
        overlays
            .unbounded_send(Overlay::NeedsAccessibility)
            .unwrap();
        cx.run_until_parked();
        let window = cx.windows();
        assert!(has(window[0], "open-accessibility", cx));

        let shortcut = Shortcut {
            control: false,
            option: true,
            shift: false,
            command: true,
        };
        overlays
            .unbounded_send(Overlay::Ready { shortcut })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.windows(), window, "it is the same window");
        assert!(has(window[0], "open-settings", cx));
        assert!(!has(window[0], "open-accessibility", cx));
        assert_eq!(cx.update(|cx| cx.active_window()), None);
    }

    #[gpui::test]
    fn the_core_decides_when_the_window_goes_away(cx: &mut TestAppContext) {
        let (overlays, _) = follow(cx);
        overlays.unbounded_send(COPIED).unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
    }

    #[gpui::test]
    fn the_window_closes_when_the_core_stops(cx: &mut TestAppContext) {
        let (overlays, _) = follow(cx);
        overlays.unbounded_send(listening(0)).unwrap();
        cx.run_until_parked();
        drop(overlays);
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 0);
    }

    #[gpui::test]
    fn a_new_phrase_gets_a_new_window_even_when_states_pile_up(cx: &mut TestAppContext) {
        let (overlays, _) = follow(cx);
        overlays.unbounded_send(COPIED).unwrap();
        cx.run_until_parked();
        let first = cx.windows();

        overlays.unbounded_send(Overlay::Hidden).unwrap();
        overlays.unbounded_send(listening(0)).unwrap();
        overlays.unbounded_send(listening(1)).unwrap();
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
        assert_ne!(cx.windows(), first);
    }

    #[gpui::test]
    fn a_click_on_try_again_reaches_the_core(cx: &mut TestAppContext) {
        let (overlays, sent) = follow(cx);
        overlays
            .unbounded_send(Overlay::Failed {
                kind: FailureKind::TimedOut,
                can_try_again: true,
            })
            .unwrap();
        cx.run_until_parked();
        let window = cx.windows()[0];
        let mut window = VisualTestContext::from_window(window, cx);
        let button = window.debug_bounds("try-again").unwrap();
        window.simulate_click(button.center(), Modifiers::none());
        assert_eq!(*sent.borrow(), [Command::TryAgain]);
    }

    #[test]
    fn the_window_never_asks_for_the_focus() {
        let options = window_options();
        assert_eq!(options.kind, WindowKind::PopUp);
        assert!(!options.focus);
        assert!(!options.show, "it is only shown after the focus check");
        assert!(options.titlebar.is_none());
    }

    #[test]
    fn the_window_sits_above_the_dock_at_the_center() {
        let screen = Bounds::new(point(px(0.), px(33.)), size(px(1440.), px(800.)));
        let window = bounds_in(screen);
        assert_eq!(window.size, SIZE);
        assert_eq!(window.center().x, screen.center().x);
        assert_eq!(window.bottom(), screen.bottom() - MARGIN);
    }
}
