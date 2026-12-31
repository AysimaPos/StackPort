//! A sentence for the user, in both languages.
//!
//! Which one is shown is decided when it leaves the backend, not when it is written: a service
//! note or a job title made before the language was changed reads right after it too.
use std::fmt;
use std::ops::Deref;

use serde::{Serialize, Serializer};

use super::lang::{self, Language};

/// `Box<str>` because three of these ride in every `AppError`, which has to stay small.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Text {
    tr: Box<str>,
    /// `None` when both read the same: a path, a version, the output of a program.
    en: Option<Box<str>>,
}

/// `(Turkish, English)` for a sentence that needs no values, so it can be a `const`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair(pub &'static str, pub &'static str);

/// `msg!("{port} portu dolu", "Port {port} is taken")`: both sentences, with the arguments of
/// `format!`. The compiler refuses a message that has only one of the two, and checks the
/// placeholders of each.
macro_rules! msg {
    ($tr:literal, $en:literal $(, $($arg:tt)*)?) => {
        $crate::core::text::Text::build(
            || format!($tr $(, $($arg)*)?),
            || format!($en $(, $($arg)*)?),
        )
    };
}
pub(crate) use msg;

impl Text {
    /// Each closure runs with its own language in force, so a [`Text`] among the arguments is
    /// worded in the same language as the sentence around it.
    pub fn build(tr: impl FnOnce() -> String, en: impl FnOnce() -> String) -> Self {
        let tr = lang::with(Language::Tr, tr);
        let en = lang::with(Language::En, en);
        Self {
            en: (en != tr).then(|| en.into()),
            tr: tr.into(),
        }
    }

    /// `f` run once in each language, for what is put together from other texts.
    pub fn both(f: impl Fn() -> String) -> Self {
        Self::build(&f, &f)
    }

    pub fn as_str(&self) -> &str {
        match (lang::current(), &self.en) {
            (Language::En, Some(en)) => en,
            _ => &self.tr,
        }
    }

    /// The same change made to both, e.g. a password taken out.
    pub fn map(&self, f: impl Fn(&str) -> String) -> Self {
        Self {
            tr: f(&self.tr).into(),
            en: self.en.as_deref().map(|en| f(en).into()),
        }
    }

    pub fn join(parts: &[Text], separator: &str) -> Self {
        Self::both(|| {
            let parts: Vec<&str> = parts.iter().map(Text::as_str).collect();
            parts.join(separator)
        })
    }
}

impl Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}
impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}
impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}
impl Serialize for Text {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self)
    }
}

impl From<String> for Text {
    fn from(tr: String) -> Self {
        Self {
            tr: tr.into(),
            en: None,
        }
    }
}
impl From<&str> for Text {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}
impl From<&String> for Text {
    fn from(text: &String) -> Self {
        text.as_str().into()
    }
}
impl From<&Text> for Text {
    fn from(text: &Text) -> Self {
        text.clone()
    }
}
impl From<Pair> for Text {
    fn from(Pair(tr, en): Pair) -> Self {
        Self {
            tr: tr.into(),
            en: (en != tr).then(|| en.into()),
        }
    }
}

impl fmt::Display for Pair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&Text::from(*self), f)
    }
}

impl PartialEq<Pair> for Text {
    fn eq(&self, other: &Pair) -> bool {
        *self.tr == *other.0 && self.en.as_deref().unwrap_or(&self.tr) == other.1
    }
}
impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}
impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}
impl PartialEq<String> for Text {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other
    }
}

#[cfg(test)]
#[path = "text_guard_tests.rs"]
mod guard;
#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
