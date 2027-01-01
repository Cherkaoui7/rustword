mod dictionary;
mod freedict;
mod grammar;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    EnglishUs,
    French,
    Arabic,
}

impl Language {
    pub fn label(self) -> &'static str {
        match self {
            Self::EnglishUs => "English (US)",
            Self::French => "French (France)",
            Self::Arabic => "Arabic",
        }
    }

    pub fn is_french(self) -> bool {
        self == Self::French
    }

    pub fn is_english(self) -> bool {
        self == Self::EnglishUs
    }
}

pub fn misspelled_ranges(text: &str, language: Language) -> Vec<(usize, usize)> {
    if language.is_english() {
        return grammar::english_misspelled_ranges(text);
    }
    dictionary::misspelled_ranges(text, language)
}

pub fn word_bounds(text: &str, position: usize, language: Language) -> (usize, usize) {
    dictionary::word_bounds(text, position, language)
}
