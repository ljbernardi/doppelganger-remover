//! Texts in English (default) and Portuguese.
//!
//! Both versions of each text sit side by side in the code, in [`t`] for fixed
//! texts and in `tf!` for texts with values. This way the compiler guarantees
//! that no translation is missing, and whoever changes a text sees the other
//! one.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Language {
    #[default]
    English,
    Portuguese,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Portuguese];

    /// The name always appears in its own language, for those who cannot read
    /// the current one.
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Portuguese => "Português (Brasil)",
        }
    }

    /// How the language is written in the settings file.
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Portuguese => "pt-BR",
        }
    }
}

pub use stored::{current, set_current};

/// Fixed text in the current language.
pub fn t(english: &'static str, portuguese: &'static str) -> &'static str {
    match current() {
        Language::English => english,
        Language::Portuguese => portuguese,
    }
}

/// Like `format!`, with one template per language: `tf!("{n} of {m}", "{n} de
/// {m}")`.
macro_rules! tf {
    ($english:literal, $portuguese:literal $(, $($value:tt)*)?) => {
        match $crate::language::current() {
            $crate::language::Language::English => format!($english $(, $($value)*)?),
            $crate::language::Language::Portuguese => format!($portuguese $(, $($value)*)?),
        }
    };
}
pub(crate) use tf;

/// English name of the Recycle Bin, which depends on the system.
pub const BIN: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

/// The language applies to the whole program, including the other threads.
#[cfg(not(test))]
mod stored {
    use super::Language;
    use std::sync::atomic::{AtomicBool, Ordering};

    static PORTUGUESE: AtomicBool = AtomicBool::new(false);

    pub fn current() -> Language {
        if PORTUGUESE.load(Ordering::Relaxed) {
            Language::Portuguese
        } else {
            Language::English
        }
    }

    pub fn set_current(lang: Language) {
        PORTUGUESE.store(lang == Language::Portuguese, Ordering::Relaxed);
    }
}

/// In the tests, which run at the same time, each thread has its own.
#[cfg(test)]
mod stored {
    use super::Language;
    use std::cell::Cell;

    thread_local!(static LANGUAGE: Cell<Language> = const { Cell::new(Language::English) });

    pub fn current() -> Language {
        LANGUAGE.get()
    }

    pub fn set_current(lang: Language) {
        LANGUAGE.set(lang);
    }
}
