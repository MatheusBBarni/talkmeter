use super::clipboard::{TEXT, TRANSIENT};
use super::testing::{Board, FakeKey};
use super::*;

fn paster(board: &Board, result: Option<KeyError>) -> (Paster, FakeKey) {
    let key = FakeKey::reading(board, result);
    let paster = Paster::new(board.open(), Box::new(key.clone()), Duration::ZERO);
    (paster, key)
}

const RICH: &[&[(&str, &[u8])]] = &[
    &[
        ("public.utf8-plain-text", b"first"),
        ("public.html", b"<b>first</b>"),
        ("com.example.private", &[0, 159, 146, 150, 255]),
    ],
    &[("public.png", &[0x89, b'P', b'N', b'G', 0])],
];

#[test]
fn the_app_reads_the_text_and_every_old_item_and_type_comes_back() {
    let board = Board::new();
    board.put(RICH);
    let before = board.read();
    assert_eq!(before.len(), 2);

    let (paster, key) = paster(&board, None);
    let (delivery, previous) = paster.paste("dictated", false);
    assert_eq!(delivery, Delivery::Done);
    assert_eq!(key.seen(), [Some("dictated".into())]);
    assert_eq!(board.text().as_deref(), Some("dictated"));

    paster.restore(previous.expect("there is something to restore"));
    assert_eq!(board.read(), before);
}

#[test]
fn an_empty_clipboard_goes_back_to_empty() {
    let board = Board::new();
    let (paster, _) = paster(&board, None);
    let (_, previous) = paster.paste("dictated", false);
    paster.restore(previous.expect("an empty clipboard is restored too"));
    assert_eq!(board.read(), Vec::<Vec<(String, Vec<u8>)>>::new());
}

#[test]
fn what_the_user_copied_in_the_meantime_is_not_overwritten() {
    let board = Board::new();
    board.put(&[&[(TEXT, b"old")]]);
    let (paster, _) = paster(&board, None);
    let (_, previous) = paster.paste("dictated", false);
    board.put(&[&[(TEXT, b"new")]]);
    paster.restore(previous.unwrap());
    assert_eq!(board.text().as_deref(), Some("new"));
}

#[test]
fn clipboard_managers_are_told_to_skip_only_the_temporary_text() {
    let board = Board::new();
    let (paster, _) = paster(&board, None);
    let (_, previous) = paster.paste("temporary", false);
    assert!(board.has(TRANSIENT));
    drop(previous);
    let (_, previous) = paster.paste("kept", true);
    assert!(previous.is_none());
    assert!(!board.has(TRANSIENT));
    assert_eq!(board.text().as_deref(), Some("kept"));
}

#[test]
fn copying_presses_no_key_and_keeps_the_text() {
    let board = Board::new();
    board.put(RICH);
    let (paster, key) = paster(&board, None);
    assert_eq!(paster.copy("dictated"), Delivery::Done);
    assert!(key.seen().is_empty());
    assert_eq!(board.text().as_deref(), Some("dictated"));
    assert!(!board.has(TRANSIENT));
}

#[test]
fn a_refused_key_leaves_the_text_for_the_user_to_paste() {
    for (error, delivery) in [
        (KeyError::PermissionDenied, Delivery::PermissionDenied),
        (KeyError::Failed, Delivery::KeyFailed),
    ] {
        let board = Board::new();
        board.put(RICH);
        let (paster, _) = paster(&board, Some(error));
        let (result, previous) = paster.paste("dictated", false);
        assert_eq!(result, delivery);
        assert!(previous.is_none());
        assert_eq!(board.text().as_deref(), Some("dictated"));
        assert!(!board.has(TRANSIENT));
    }
}

#[test]
fn text_with_accents_and_emoji_survives() {
    let board = Board::new();
    let (paster, key) = paster(&board, None);
    let text = "ação 🎙️\nsegunda linha";
    let _ = paster.paste(text, true);
    assert_eq!(key.seen(), [Some(text.into())]);
}
