use super::Language;
use flate2::read::MultiGzDecoder;
use std::collections::HashSet;
use std::io::Read;
use std::sync::OnceLock;

fn decode_index(bytes: &[u8]) -> HashSet<String> {
    let mut decoded = Vec::new();
    if MultiGzDecoder::new(bytes).read_to_end(&mut decoded).is_err() {
        return HashSet::new();
    }

    let mut words = HashSet::new();
    let mut cursor = 0;
    while cursor < decoded.len() {
        let Some(relative_end) = decoded[cursor..].iter().position(|byte| *byte == 0) else { break };
        let word_end = cursor + relative_end;
        let record = word_end.saturating_add(1);
        let Some(fields_end) = record.checked_add(8) else { break };
        if fields_end > decoded.len() { break; }
        if let Ok(word) = std::str::from_utf8(&decoded[cursor..word_end]) {
            let normalized = word.trim().to_lowercase();
            if is_single_word(&normalized) {
                words.insert(normalized);
            }
        }
        cursor = fields_end;
    }
    words
}

fn is_single_word(word: &str) -> bool {
    word.chars().count() > 1
        && word.chars().any(char::is_alphabetic)
        && word.chars().all(|character| {
            character.is_alphabetic() || matches!(character, '\'' | '’' | '-' | '‐' | '‑')
        })
}

fn english_words() -> &'static HashSet<String> {
    static WORDS: OnceLock<HashSet<String>> = OnceLock::new();
    WORDS.get_or_init(|| {
        let mut words = decode_index(include_bytes!("../../assets/eng-fra/eng-fra.idx.gz"));
        words.extend(decode_index(include_bytes!("../../assets/eng-ara/eng-ara.idx.gz")));
        words
    })
}

fn french_words() -> &'static HashSet<String> {
    static WORDS: OnceLock<HashSet<String>> = OnceLock::new();
    WORDS.get_or_init(|| decode_index(include_bytes!("../../assets/fra-eng/fra-eng.idx.gz")))
}

fn arabic_words() -> &'static HashSet<String> {
    static WORDS: OnceLock<HashSet<String>> = OnceLock::new();
    WORDS.get_or_init(|| decode_index(include_bytes!("../../assets/ara-eng/ara-eng.idx.gz")))
}

fn words(language: Language) -> &'static HashSet<String> {
    match language {
        Language::EnglishUs => english_words(),
        Language::French => french_words(),
        Language::Arabic => arabic_words(),
    }
}

pub(super) fn contains(word: &str, language: Language) -> bool {
    words(language).contains(&word.to_lowercase())
}

