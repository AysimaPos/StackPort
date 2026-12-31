use super::*;

fn preferred(codes: &[&str]) -> Language {
    Language::preferred(codes.iter().map(|code| code.to_string()))
}

/// StackPort speaks two languages, so a first start picks the one the user reads better: Turkish
/// when it is on their list before English, English for everybody else.
#[test]
fn a_first_start_follows_the_languages_of_the_mac() {
    assert_eq!(preferred(&["tr-TR", "en-US"]), Language::Tr);
    assert_eq!(preferred(&["tr"]), Language::Tr);
    assert_eq!(preferred(&["en-US", "tr-TR"]), Language::En);
    assert_eq!(preferred(&["de-DE", "tr-DE", "en-DE"]), Language::Tr);
    assert_eq!(preferred(&["de-DE", "fr-FR"]), Language::En);
    assert_eq!(preferred(&[]), Language::En);
    // Not every code that begins with these letters is one of the two.
    assert_eq!(preferred(&["trv-TW"]), Language::En);
}

#[test]
fn a_language_and_its_code_are_the_same_thing() {
    for language in [Language::Tr, Language::En] {
        assert_eq!(Language::from_code(language.code()), language);
    }
}

/// The default of the config is asked in every test; it may not depend on the Mac they run on.
#[test]
fn without_an_answer_from_macos_the_default_is_turkish() {
    assert_eq!(system(), Language::Tr);
}
