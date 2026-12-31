//! The macOS pasteboard, with every item and every type.

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::sel;
use objc2_app_kit::{NSPasteboard, NSPasteboardAccessBehavior, NSPasteboardItem};
use objc2_foundation::{NSArray, NSData, NSObjectProtocol, NSString};

pub(super) const TEXT: &str = "public.utf8-plain-text";
/// Asks clipboard managers not to record a content that is about to go away.
/// See <https://nspasteboard.org>.
pub(super) const TRANSIENT: &str = "org.nspasteboard.TransientType";

/// Which pasteboard to use.
#[derive(Debug, Clone)]
pub enum Clipboard {
    /// The one behind `Cmd+C` and `Cmd+V`.
    General,
    /// A private one, for tests.
    Named(String),
}

type Item = Vec<(Retained<NSString>, Retained<NSData>)>;

/// Everything a pasteboard holds.
#[derive(Debug)]
pub(super) struct Content(Vec<Item>);

impl Clipboard {
    fn board(&self) -> Retained<NSPasteboard> {
        match self {
            Self::General => NSPasteboard::generalPasteboard(),
            Self::Named(name) => NSPasteboard::pasteboardWithName(&NSString::from_str(name)),
        }
    }

    /// Changes every time someone writes to the clipboard.
    pub(super) fn change_count(&self) -> isize {
        self.board().changeCount()
    }

    /// Reads all the content, or `None` when the user denied it to this app.
    ///
    /// Since macOS 15.4 a read by code can make the system ask the user first,
    /// and this call then waits for the answer.
    pub(super) fn save(&self) -> Option<Content> {
        let board = self.board();
        let can_tell = board.respondsToSelector(sel!(accessBehavior));
        if can_tell && board.accessBehavior() == NSPasteboardAccessBehavior::AlwaysDeny {
            return None;
        }
        let items = board.pasteboardItems()?;
        let content = autoreleasepool(|_| {
            items
                .iter()
                .map(|item| {
                    item.types()
                        .iter()
                        .filter_map(|kind| item.dataForType(&kind).map(|data| (kind, data)))
                        .collect::<Item>()
                })
                .filter(|item| !item.is_empty())
                .collect()
        });
        Some(Content(content))
    }

    /// Replaces the content.
    pub(super) fn write(&self, content: &Content) -> bool {
        let board = self.board();
        board.clearContents();
        if content.0.is_empty() {
            return true;
        }
        let items: Vec<_> = content
            .0
            .iter()
            .map(|types| {
                let item = NSPasteboardItem::new();
                for (kind, data) in types {
                    item.setData_forType(data, kind);
                }
                ProtocolObject::from_retained(item)
            })
            .collect();
        board.writeObjects(&NSArray::from_retained_slice(&items))
    }

    /// Replaces the content with a text.
    pub(super) fn write_text(&self, text: &str, transient: bool) -> bool {
        let mut item = vec![(
            NSString::from_str(TEXT),
            NSData::with_bytes(text.as_bytes()),
        )];
        if transient {
            item.push((NSString::from_str(TRANSIENT), NSData::new()));
        }
        self.write(&Content(vec![item]))
    }
}

#[cfg(test)]
impl Clipboard {
    pub(super) fn clear(&self) {
        self.board().clearContents();
    }

    /// Removes a private pasteboard from the system.
    pub(super) fn release(&self) {
        assert!(matches!(self, Self::Named(_)));
        let board = self.board();
        // Safety: the method takes nothing and returns nothing, and this is a
        // pasteboard that the test created.
        let () = unsafe { objc2::msg_send![&board, releaseGlobally] };
    }

    pub(super) fn put_raw(&self, items: Vec<Vec<(String, Vec<u8>)>>) -> bool {
        let items = items.into_iter().map(|item| {
            item.iter()
                .map(|(kind, data)| (NSString::from_str(kind), NSData::with_bytes(data)))
                .collect()
        });
        self.write(&Content(items.collect()))
    }

    pub(super) fn read_raw(&self) -> Vec<Vec<(String, Vec<u8>)>> {
        let content = self.save().expect("a private pasteboard is readable");
        content
            .0
            .iter()
            .map(|item| {
                item.iter()
                    .map(|(kind, data)| (kind.to_string(), data.to_vec()))
                    .collect()
            })
            .collect()
    }
}
