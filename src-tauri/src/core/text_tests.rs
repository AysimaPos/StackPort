use super::*;
use crate::core::errors::{AppError, ErrorKind};

fn english<R>(f: impl FnOnce() -> R) -> R {
    lang::with(Language::En, f)
}

#[test]
fn a_text_is_worded_when_it_is_read_not_when_it_is_written() {
    let port = 80;
    let text = msg!("{port} portu dolu", "Port {port} is taken");
    assert_eq!(text, "80 portu dolu");
    assert_eq!(serde_json::to_value(&text).unwrap(), "80 portu dolu");
    english(|| {
        assert_eq!(text, "Port 80 is taken");
        assert_eq!(serde_json::to_value(&text).unwrap(), "Port 80 is taken");
    });
    assert_eq!(text.to_string(), "80 portu dolu");
}

#[test]
fn a_text_inside_another_follows_the_sentence_around_it() {
    let who = msg!("bilinmeyen bir süreç", "an unknown process");
    // Built while English is in force, and still right in Turkish.
    let text = english(|| msg!("{} kullanıyor", "{} uses it", who));
    assert_eq!(text, "bilinmeyen bir süreç kullanıyor");
    assert_eq!(english(|| text.to_string()), "an unknown process uses it");

    let joined = Text::join(&[who, "nginx".into()], ", ");
    assert_eq!(joined, "bilinmeyen bir süreç, nginx");
    assert_eq!(english(|| joined.to_string()), "an unknown process, nginx");
}

#[test]
fn plain_text_reads_the_same_in_both() {
    let text = Text::from("no such file");
    assert_eq!(english(|| text.to_string()), text.to_string());
}

#[test]
fn a_change_reaches_both_sentences() {
    let text = msg!("gizli yanlış", "gizli is wrong").map(|s| s.replace("gizli", "***"));
    assert_eq!(text, "*** yanlış");
    assert_eq!(english(|| text.to_string()), "*** is wrong");
}

const HINT: Pair = Pair("Tekrar dene", "Try again");

#[test]
fn an_error_crosses_the_boundary_in_the_chosen_language() {
    let e = AppError::new(
        ErrorKind::PortInUse,
        msg!("80 portu dolu", "Port 80 is taken"),
    )
    .hint(HINT);
    let wire = english(|| serde_json::to_value(&e).unwrap());
    assert_eq!(wire["message"], "Port 80 is taken");
    assert_eq!(wire["hint"], "Try again");
    assert_eq!(serde_json::to_value(&e).unwrap()["hint"], "Tekrar dene");
}
