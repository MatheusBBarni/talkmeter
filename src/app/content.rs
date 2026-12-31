//! Turns the [`Overlay`] of the core into what the floating window writes.
//!
//! There is no GPUI here, so every state can be checked without a window.

use super::strings;
use crate::core::{
    cost::Cost,
    overlay::{FailureKind, Overlay},
};

/// The meaning of the colored dot beside the title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Recording,
    Working,
    Done,
    Notice,
    Problem,
}

/// What a recording shows on the right of the title.
#[derive(Debug, Clone, PartialEq)]
pub struct Meter {
    /// Microphone level, always from 0.0 to 1.0.
    pub level: f32,
    pub elapsed: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Content {
    pub tone: Tone,
    pub title: &'static str,
    /// One or two short lines under the title.
    pub details: Vec<String>,
    pub meter: Option<Meter>,
    /// After a failure, the label of the button that gives up on the phrase. It
    /// comes with "Try again".
    pub erase: Option<&'static str>,
}

impl Content {
    /// `None` when there is nothing to show.
    pub fn of(overlay: &Overlay) -> Option<Self> {
        let plain = |tone, title, details| Self {
            tone,
            title,
            details,
            meter: None,
            erase: None,
        };
        Some(match *overlay {
            Overlay::Hidden => return None,
            Overlay::Listening {
                mode,
                elapsed,
                level,
                field,
            } => Self {
                meter: Some(Meter {
                    level: if level.is_nan() {
                        0.0
                    } else {
                        level.clamp(0.0, 1.0)
                    },
                    elapsed: strings::elapsed(elapsed),
                }),
                ..plain(
                    Tone::Recording,
                    strings::LISTENING,
                    vec![
                        strings::field(field).into(),
                        strings::how_to_finish(mode).into(),
                    ],
                )
            },
            Overlay::Transcribing { shortcut_ignored } => plain(
                Tone::Working,
                strings::TRANSCRIBING,
                shortcut_ignored
                    .then(|| strings::SHORTCUT_IGNORED.into())
                    .into_iter()
                    .collect(),
            ),
            Overlay::Pasted { cost, today } => {
                plain(Tone::Done, strings::PASTED, costs(cost, today))
            }
            Overlay::Copied { cost, today } => {
                plain(Tone::Notice, strings::COPIED, costs(cost, today))
            }
            Overlay::NothingRecognized { cost } => {
                plain(Tone::Notice, strings::NOTHING_RECOGNIZED, costs(cost, None))
            }
            Overlay::Failed { kind } => {
                let (kept, erase) = match kind {
                    FailureKind::NotDelivered => (
                        vec![strings::TEXT_KEPT.into(), strings::NOT_SENT_AGAIN.into()],
                        strings::ERASE_TEXT,
                    ),
                    _ => (vec![strings::AUDIO_KEPT.into()], strings::ERASE_AUDIO),
                };
                Self {
                    erase: Some(erase),
                    ..plain(Tone::Problem, strings::failure(kind), kept)
                }
            }
        })
    }

    /// The same information in one sentence, for VoiceOver.
    ///
    /// It leaves the timer and the level out, because they change all the time.
    pub fn spoken(&self) -> String {
        std::iter::once(self.title)
            .chain(self.details.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(". ")
    }
}

fn costs(cost: Cost, today: Option<Cost>) -> Vec<String> {
    std::iter::once(strings::cost_with_origin(cost))
        .chain(today.map(strings::today))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::core::cost::Cost;
    use crate::core::overlay::{FieldStatus, ListenMode};

    fn listening(mode: ListenMode, level: f32, field: FieldStatus) -> Overlay {
        Overlay::Listening {
            mode,
            elapsed: Duration::from_secs(7),
            level,
            field,
        }
    }

    fn content(overlay: Overlay) -> Content {
        Content::of(&overlay).expect("this state is visible")
    }

    #[test]
    fn hidden_shows_nothing() {
        assert_eq!(Content::of(&Overlay::Hidden), None);
    }

    #[test]
    fn listening_shows_time_level_and_how_to_finish() {
        let shown = content(listening(ListenMode::Hold, 0.5, FieldStatus::Active));
        assert_eq!(shown.tone, Tone::Recording);
        assert_eq!(shown.title, "Listening");
        assert_eq!(
            shown.meter,
            Some(Meter {
                level: 0.5,
                elapsed: "0:07".into()
            })
        );
        assert_eq!(
            shown.details,
            ["Will paste in the active field", "Release to finish"]
        );
        assert_eq!(shown.erase, None);

        let hands_free = content(listening(ListenMode::HandsFree, 0.5, FieldStatus::Active));
        assert_eq!(hands_free.details[1], "Tap to finish, Esc to cancel");
    }

    #[test]
    fn listening_says_when_there_is_no_field() {
        let detail = |field| content(listening(ListenMode::Hold, 0.5, field)).details[0].clone();
        assert_eq!(detail(FieldStatus::Inactive), "No text field, will copy");
        assert_eq!(
            detail(FieldStatus::Uncertain),
            "Text field unknown, will paste and copy"
        );
    }

    #[test]
    fn the_level_stays_in_range() {
        for (raw, shown) in [(-1.0, 0.0), (2.0, 1.0), (f32::NAN, 0.0)] {
            let meter = content(listening(ListenMode::Hold, raw, FieldStatus::Active)).meter;
            assert_eq!(meter.unwrap().level, shown);
        }
    }

    #[test]
    fn transcribing_warns_about_the_ignored_shortcut() {
        let calm = content(Overlay::Transcribing {
            shortcut_ignored: false,
        });
        assert_eq!(calm.tone, Tone::Working);
        assert_eq!(calm.title, "Transcribing");
        assert!(calm.details.is_empty());

        let pressed = content(Overlay::Transcribing {
            shortcut_ignored: true,
        });
        assert_eq!(pressed.title, "Transcribing");
        assert_eq!(pressed.details, ["Shortcut ignored until this is done"]);
    }

    #[test]
    fn pasted_shows_the_cost_and_the_total_of_the_day() {
        let shown = content(Overlay::Pasted {
            cost: Cost::Exact(12.0),
            today: Some(Cost::Estimated(34.0)),
        });
        assert_eq!(shown.tone, Tone::Done);
        assert_eq!(shown.title, "Pasted");
        assert_eq!(shown.details, ["12 credits", "Today: ~34 credits"]);
    }

    #[test]
    fn a_missing_total_leaves_no_trace() {
        let shown = content(Overlay::Pasted {
            cost: Cost::Unknown,
            today: None,
        });
        assert_eq!(shown.details, ["Cost unavailable"]);
    }

    #[test]
    fn copied_tells_how_to_paste_and_what_it_cost() {
        let shown = content(Overlay::Copied {
            cost: Cost::Approximate(12.0),
            today: Some(Cost::Unknown),
        });
        assert_eq!(shown.tone, Tone::Notice);
        assert_eq!(shown.title, "Text copied. Paste with Cmd+V");
        assert_eq!(
            shown.details,
            [
                "~12 credits, from balance change",
                "Today: cost unavailable"
            ]
        );
    }

    #[test]
    fn nothing_recognized_still_shows_the_cost() {
        let shown = content(Overlay::NothingRecognized {
            cost: Cost::Estimated(1.0),
        });
        assert_eq!(shown.tone, Tone::Notice);
        assert_eq!(shown.title, "Nothing recognized");
        assert_eq!(shown.details, ["~1 credit, from audio length"]);
        assert_eq!(shown.erase, None);
    }

    #[test]
    fn only_a_failure_offers_to_try_again() {
        let shown = content(Overlay::Failed {
            kind: FailureKind::Offline,
        });
        assert_eq!(shown.tone, Tone::Problem);
        assert_eq!(shown.title, "No internet connection");
        assert_eq!(shown.details, ["Your audio is still in memory"]);
        assert_eq!(shown.erase, Some("Erase audio"));
    }

    #[test]
    fn a_text_that_was_not_delivered_does_not_blame_the_transcription() {
        let shown = content(Overlay::Failed {
            kind: FailureKind::NotDelivered,
        });
        assert_eq!(shown.tone, Tone::Problem);
        assert_eq!(shown.title, "Could not copy the text");
        assert_eq!(
            shown.details,
            [
                "Your text is still in memory",
                "Trying again has no extra cost"
            ]
        );
        assert_eq!(shown.erase, Some("Erase text"));
    }

    #[test]
    fn spoken_text_reads_the_title_and_the_details() {
        let shown = content(Overlay::Copied {
            cost: Cost::Exact(12.0),
            today: None,
        });
        assert_eq!(shown.spoken(), "Text copied. Paste with Cmd+V. 12 credits");

        let listening = content(listening(ListenMode::Hold, 0.5, FieldStatus::Active));
        assert!(!listening.spoken().contains("0:07"));
    }
}
