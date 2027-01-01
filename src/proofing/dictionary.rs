use super::Language;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
struct AffixRule {
    flag: String,
    prefix: bool,
    cross_product: bool,
    strip: String,
    add: String,
    condition: regex::Regex,
}

struct Dictionary {
    words: HashSet<String>,
    flags: HashMap<String, Vec<String>>,
    affixes: Vec<AffixRule>,
}

impl Dictionary {
    fn contains(&self, word: &str) -> bool {
        if self.words.contains(word) { return true; }
        for outer in &self.affixes {
            let Some(intermediate) = remove_affix(word, outer) else { continue; };
            if self.flags.get(&intermediate).is_some_and(|flags| flags.contains(&outer.flag))
                && outer.condition.is_match(&intermediate)
            { return true; }
            if !outer.cross_product { continue; }
            for inner in &self.affixes {
                if outer.prefix == inner.prefix || !inner.cross_product { continue; }
                let Some(root) = remove_affix(&intermediate, inner) else { continue; };
                let Some(flags) = self.flags.get(&root) else { continue; };
                if flags.contains(&outer.flag) && flags.contains(&inner.flag)
                    && outer.condition.is_match(&intermediate) && inner.condition.is_match(&root)
                { return true; }
            }
        }
        if word.contains(['\'', '’']) {
            if ["aujourd'hui", "prud'homme", "presqu'île", "quelqu'un", "quelqu'une"]
                .iter().any(|known| word == *known)
            { return true; }
            let parts: Vec<_> = word.split(['\'', '’']).filter(|part| !part.is_empty()).collect();
            return !parts.is_empty() && parts.iter().all(|part| {
                matches!(*part, "l" | "d" | "j" | "m" | "n" | "s" | "c" | "qu" | "t" | "jusqu" | "lorsqu" | "quoiqu")
                    || self.contains(part)
            });
        }
        if word.contains(['-', '‐', '‑']) {
            let parts: Vec<_> = word.split(['-', '‐', '‑']).filter(|part| !part.is_empty()).collect();
            return !parts.is_empty() && parts.iter().all(|part| self.contains(part));
        }
        false
    }
}

fn english() -> &'static Dictionary {
    static DICT: OnceLock<Dictionary> = OnceLock::new();
    DICT.get_or_init(|| load(include_str!("../../assets/en_US.aff"), include_str!("../../assets/en_US.dic")))
}
fn french() -> &'static Dictionary {
    static DICT: OnceLock<Dictionary> = OnceLock::new();
    DICT.get_or_init(|| load(include_str!("../../assets/fr_FR.aff"), include_str!("../../assets/fr_FR.dic")))
}
fn get(language: Language) -> &'static Dictionary {
    if language.is_french() { french() } else { english() }
}

fn load(aff_text: &str, dic_text: &str) -> Dictionary {
    let long_flags = aff_text.lines().any(|line| line.trim() == "FLAG long");
    let mut affixes = Vec::new();
    let mut lines = aff_text.lines();
    while let Some(line) = lines.next() {
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields.len() != 4 || !matches!(fields[0], "PFX" | "SFX") { continue; }
        let prefix = fields[0] == "PFX";
        let flag = fields[1].to_owned();
        let cross_product = fields[2] == "Y";
        let count: usize = fields[3].parse().unwrap_or(0);
        for _ in 0..count {
            let Some(rule) = lines.next() else { break };
            let parts: Vec<_> = rule.split_whitespace().collect();
            if parts.len() < 5 { continue; }
            let strip = if parts[2] == "0" { "" } else { parts[2] };
            let add = parts[3].split('/').next().unwrap_or("");
            let pattern = if prefix { format!("^(?:{})", parts[4]) } else { format!("(?:{})$", parts[4]) };
            let condition = regex::Regex::new(&pattern)
                .unwrap_or_else(|_| regex::Regex::new("^.*$").expect("valid fallback regex"));
            affixes.push(AffixRule { flag: flag.clone(), prefix, cross_product, strip: strip.into(), add: add.into(), condition });
        }
    }
    let mut words = HashSet::new();
    let mut flags_by_word = HashMap::new();
    for (index, line) in dic_text.lines().enumerate() {
        if index == 0 { continue; }
        let entry = line.trim();
        if entry.is_empty() { continue; }
        let (stem, raw_flags) = entry.split_once('/').unwrap_or((entry, ""));
        let flags: Vec<String> = if long_flags {
            raw_flags.as_bytes().chunks(2).filter(|pair| pair.len() == 2)
                .map(|pair| String::from_utf8_lossy(pair).into_owned()).collect()
        } else { raw_flags.chars().map(|flag| flag.to_string()).collect() };
        let stem = normalize(stem);
        words.insert(stem.clone());
        if !flags.is_empty() { flags_by_word.insert(stem, flags); }
    }
    Dictionary { words, flags: flags_by_word, affixes }
}

fn normalize(word: &str) -> String { word.to_lowercase().replace('’', "'") }

fn remove_affix(word: &str, rule: &AffixRule) -> Option<String> {
    if rule.prefix {
        if !word.starts_with(&rule.add) { return None; }
        Some(format!("{}{}", rule.strip, &word[rule.add.len()..]))
    } else {
        if !word.ends_with(&rule.add) { return None; }
        Some(format!("{}{}", &word[..word.len() - rule.add.len()], rule.strip))
    }
}

pub(super) fn contains(word: &str, language: Language) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<(Language, String), bool>>> = OnceLock::new();
    let word = normalize(word);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(result) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&(language, word.clone())).copied() {
        return result;
    }
    let result = get(language).contains(&word) || super::freedict::contains(&word, language);
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert((language, word), result);
    result
}

pub(super) fn tokens(text: &str, language: Language) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut output = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        while at < chars.len() && !is_word_char(&chars, at, language) { at += 1; }
        let start = at;
        while at < chars.len() && is_word_char(&chars, at, language) { at += 1; }
        if start < at { output.push((start, at, normalize(&chars[start..at].iter().collect::<String>()))); }
    }
    output
}

fn is_word_char(chars: &[char], at: usize, language: Language) -> bool {
    if chars[at].is_alphanumeric() { return true; }
    let apostrophe = matches!(chars[at], '\'' | '’');
    let hyphen = language.is_french() && matches!(chars[at], '-' | '‐' | '‑');
    (apostrophe || hyphen) && at > 0 && at + 1 < chars.len()
        && chars[at - 1].is_alphabetic() && chars[at + 1].is_alphabetic()
}

pub(super) fn misspelled_ranges(text: &str, language: Language) -> Vec<(usize, usize)> {
    tokens(text, language).into_iter().filter_map(|(start, end, word)| {
        let alphabetic: Vec<char> = word.chars().filter(|ch| ch.is_alphabetic()).collect();
        let acronym = !alphabetic.is_empty() && alphabetic.iter().all(|character| character.is_uppercase());
        let known_typo = if language.is_french() { matches!(word.as_str(), "cest" | "commeme" | "cava") } else { is_common_english_typo(&word) };
        let lexical = word.chars().any(char::is_alphabetic)
            && word.chars().all(|ch| ch.is_alphabetic() || matches!(ch, '\'' | '’') || (language.is_french() && matches!(ch, '-' | '‐' | '‑')));
        (lexical && word.chars().count() > 1 && !acronym && (known_typo || !contains(&word, language))).then_some((start, end))
    }).collect()
}

fn is_common_english_typo(word: &str) -> bool {
    matches!(word, "teh" | "recieve" | "seperate" | "definately" | "occured" | "thier" | "becuase" | "hallo" | "everione" | "everyon")
}

pub(super) fn word_bounds(text: &str, position: usize, language: Language) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() { return (0, 0); }
    let mut at = position.min(chars.len() - 1);
    if chars[at].is_whitespace() && at > 0 { at -= 1; }
    if !is_word_char(&chars, at, language) { return (at, at); }
    let mut start = at;
    while start > 0 && is_word_char(&chars, start - 1, language) { start -= 1; }
    let mut end = at + 1;
    while end < chars.len() && is_word_char(&chars, end, language) { end += 1; }
    (start, end)
}
