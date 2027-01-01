use super::Language;
use super::dictionary::tokens;
use harper_core::spell::{Dictionary, FstDictionary};

pub(super) fn english_misspelled_ranges(text: &str) -> Vec<(usize, usize)> {
    let dictionary = FstDictionary::curated();
    tokens(text, Language::EnglishUs)
        .into_iter()
        .filter(|(_, _, word)| {
            word.chars().count() > 1
                && !word.chars().all(char::is_uppercase)
                && !dictionary.contains_word_str(word)
                && !super::freedict::contains(word, Language::EnglishUs)
        })
        .map(|(start, end, _)| (start, end))
        .collect()
}
