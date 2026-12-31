//! Is there a text field with the focus?
//!
//! [`classify`] holds the rules and is tested without a screen. `ax` asks
//! macOS for the [`Facts`].

mod ax;

pub use ax::{field_status, request_permission};

use crate::core::overlay::FieldStatus;

/// What macOS told us about the element with the focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// Some app asked macOS to hide the keyboard from the others, which is what
    /// happens in a password field.
    pub secure_input: bool,
    /// The app in front is Electron or Chromium. These build their
    /// accessibility tree only on demand, so silence means nothing.
    pub web_based: bool,
    pub focused: Focused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Focused {
    /// The question failed: no permission, no support or no answer in time.
    NoAnswer,
    /// The app answered that nothing has the focus.
    Nothing,
    Element(Element),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    pub role: String,
    pub subrole: String,
    /// The value can be changed, so it is not a read-only text.
    pub editable: bool,
    /// It has a text cursor.
    pub has_selection: bool,
}

/// Decides from the facts alone.
pub fn classify(facts: &Facts) -> FieldStatus {
    if facts.secure_input {
        return FieldStatus::Inactive;
    }
    let element = match &facts.focused {
        Focused::NoAnswer => return FieldStatus::Uncertain,
        Focused::Nothing if facts.web_based => return FieldStatus::Uncertain,
        Focused::Nothing => return FieldStatus::Inactive,
        Focused::Element(element) => element,
    };
    if element.subrole == "AXSecureTextField" {
        return FieldStatus::Inactive;
    }
    match element.role.as_str() {
        "AXTextField" | "AXTextArea" | "AXComboBox" if element.editable => FieldStatus::Active,
        // It may be a read-only text or a terminal, which takes a paste and
        // says that its text cannot be changed.
        "AXTextField" | "AXTextArea" | "AXComboBox" => FieldStatus::Uncertain,
        _ if element.editable && element.has_selection => FieldStatus::Active,
        // The accessibility tree is not ready yet, so all we get is the shell.
        "AXWebArea" | "AXWindow" | "AXGroup" | "AXUnknown" | "" if facts.web_based => {
            FieldStatus::Uncertain
        }
        _ => FieldStatus::Inactive,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn native(focused: Focused) -> Facts {
        Facts {
            secure_input: false,
            web_based: false,
            focused,
        }
    }

    fn web(focused: Focused) -> Facts {
        Facts {
            web_based: true,
            ..native(focused)
        }
    }

    fn element(role: &str, editable: bool) -> Focused {
        Focused::Element(Element {
            role: role.into(),
            editable,
            ..Element::default()
        })
    }

    #[test]
    fn an_editable_text_element_is_active() {
        for role in ["AXTextField", "AXTextArea", "AXComboBox"] {
            assert_eq!(classify(&native(element(role, true))), FieldStatus::Active);
            assert_eq!(classify(&web(element(role, true))), FieldStatus::Active);
        }
    }

    #[test]
    fn a_text_that_does_not_say_it_is_editable_is_uncertain() {
        // A terminal is one: it takes a paste and reports a read-only text.
        assert_eq!(
            classify(&native(element("AXTextArea", false))),
            FieldStatus::Uncertain
        );
    }

    #[test]
    fn a_password_field_never_gets_a_paste() {
        let password = Focused::Element(Element {
            role: "AXTextField".into(),
            subrole: "AXSecureTextField".into(),
            editable: true,
            has_selection: true,
        });
        assert_eq!(classify(&native(password.clone())), FieldStatus::Inactive);
        assert_eq!(classify(&web(password)), FieldStatus::Inactive);
    }

    #[test]
    fn secure_input_wins_over_everything_else() {
        // Chromium may not say that the field holds a password, but it still
        // turns secure input on for it. So does `sudo` in a terminal.
        for focused in [
            Focused::NoAnswer,
            Focused::Nothing,
            element("AXTextField", true),
            element("AXTextArea", false),
        ] {
            for web_based in [false, true] {
                let facts = Facts {
                    secure_input: true,
                    web_based,
                    focused: focused.clone(),
                };
                assert_eq!(classify(&facts), FieldStatus::Inactive, "{facts:?}");
            }
        }
    }

    #[test]
    fn an_app_that_does_not_answer_is_uncertain() {
        assert_eq!(classify(&native(Focused::NoAnswer)), FieldStatus::Uncertain);
        assert_eq!(classify(&web(Focused::NoAnswer)), FieldStatus::Uncertain);
    }

    #[test]
    fn nothing_with_the_focus_counts_only_when_the_app_can_tell() {
        assert_eq!(classify(&native(Focused::Nothing)), FieldStatus::Inactive);
        assert_eq!(classify(&web(Focused::Nothing)), FieldStatus::Uncertain);
    }

    #[test]
    fn other_elements_are_not_fields() {
        for role in ["AXButton", "AXList", "AXOutline", "AXWindow", "AXWebArea"] {
            assert_eq!(
                classify(&native(element(role, false))),
                FieldStatus::Inactive,
                "{role}"
            );
        }
    }

    #[test]
    fn a_web_container_with_the_focus_is_uncertain() {
        for role in ["AXWebArea", "AXWindow", "AXGroup", "AXUnknown", ""] {
            assert_eq!(
                classify(&web(element(role, false))),
                FieldStatus::Uncertain,
                "{role}"
            );
        }
        assert_eq!(
            classify(&web(element("AXButton", false))),
            FieldStatus::Inactive
        );
    }

    #[test]
    fn a_custom_editor_with_a_text_cursor_is_active() {
        let editor = Focused::Element(Element {
            role: "AXGroup".into(),
            editable: true,
            has_selection: true,
            ..Element::default()
        });
        assert_eq!(classify(&native(editor)), FieldStatus::Active);
        // A slider is editable too, but it has no cursor.
        assert_eq!(
            classify(&native(element("AXSlider", true))),
            FieldStatus::Inactive
        );
    }
}
