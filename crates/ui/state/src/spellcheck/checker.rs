use std::collections::HashSet;
use std::ops::Range;

const APOSTROPHES: [char; 2] = ['\'', '\u{2019}'];
const SUGGESTION_LIMIT: usize = 5;

const ITALIAN_ELISIONS: &[&str] = &[
    "dell", "dall", "nell", "sull", "coll", "pell", "quest", "quell", "gliel", "all", "cos", "un",
    "l", "d", "c", "s", "m", "t", "v", "n",
];

/// Strips common Italian elision prefixes (`l'amico` -> `amico`, `all'utente` -> `utente`) so
/// Hunspell dictionaries accept valid elided forms.
fn strip_italian_elision(word: &str) -> Option<&str> {
    let split = word.find(APOSTROPHES.as_slice())?;
    let prefix = &word[..split];
    let rest_start = split + word[split..].chars().next()?.len_utf8();
    let rest = &word[rest_start..];
    if rest.chars().count() < 2 {
        return None;
    }
    let lower_prefix = prefix.to_lowercase();
    ITALIAN_ELISIONS
        .iter()
        .any(|elision| *elision == lower_prefix)
        .then_some(rest)
}

pub struct Speller {
    dictionaries: Vec<spellbook::Dictionary>,
    #[cfg(target_os = "macos")]
    languages: Vec<String>,
}

impl Speller {
    pub fn new(dictionaries: Vec<spellbook::Dictionary>) -> Self {
        Self {
            dictionaries,
            #[cfg(target_os = "macos")]
            languages: Vec::new(),
        }
    }

    pub fn new_with_languages(
        dictionaries: Vec<spellbook::Dictionary>,
        languages: Vec<String>,
    ) -> Self {
        #[cfg(not(target_os = "macos"))]
        let _ = languages;
        Self {
            dictionaries,
            #[cfg(target_os = "macos")]
            languages,
        }
    }

    pub fn is_empty(&self) -> bool {
        #[cfg(target_os = "macos")]
        if !self.languages.is_empty() {
            return false;
        }
        self.dictionaries.is_empty()
    }

    pub fn check(&self, word: &str, own_words: &HashSet<String>) -> bool {
        if own_words.contains(word) || own_words.contains(&word.to_lowercase()) {
            return true;
        }
        #[cfg(target_os = "macos")]
        if !self.languages.is_empty() {
            return super::macos::check_word(word, &self.languages);
        }
        if self.dictionaries.is_empty() {
            return true;
        }
        if self
            .dictionaries
            .iter()
            .any(|dictionary| dictionary.check(word))
        {
            return true;
        }
        strip_italian_elision(word).is_some_and(|stem| {
            self.dictionaries
                .iter()
                .any(|dictionary| dictionary.check(stem))
        })
    }

    pub fn misspelled(&self, text: &str, own_words: &HashSet<String>) -> Vec<Range<usize>> {
        if self.is_empty() {
            return Vec::new();
        }
        words(text)
            .into_iter()
            .filter(|range| !self.check(&text[range.clone()], own_words))
            .collect()
    }

    pub fn suggestions(&self, word: &str) -> Vec<String> {
        #[cfg(target_os = "macos")]
        if !self.languages.is_empty() {
            let native = super::macos::suggestions_for(word, &self.languages, SUGGESTION_LIMIT);
            if !native.is_empty() || self.dictionaries.is_empty() {
                return native;
            }
        }
        let mut suggestions: Vec<String> = Vec::new();
        let mut found = Vec::new();
        for dictionary in &self.dictionaries {
            found.clear();
            dictionary.suggest(word, &mut found);
            for suggestion in found.drain(..) {
                if !suggestions.contains(&suggestion) {
                    suggestions.push(suggestion);
                }
            }
        }
        let word: Vec<char> = word.to_lowercase().chars().collect();
        suggestions.sort_by_cached_key(|suggestion| {
            let candidate: Vec<char> = suggestion.to_lowercase().chars().collect();
            edit_distance(&word, &candidate)
        });
        suggestions.truncate(SUGGESTION_LIMIT);
        suggestions
    }
}

fn edit_distance(left: &[char], right: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut before_previous = previous.clone();
    for (row, left_char) in left.iter().enumerate() {
        let mut current = vec![row + 1; right.len() + 1];
        for (column, right_char) in right.iter().enumerate() {
            let cost = usize::from(left_char != right_char);
            current[column + 1] = (previous[column] + cost)
                .min(previous[column + 1] + 1)
                .min(current[column] + 1);
            if row > 0
                && column > 0
                && *left_char == right[column - 1]
                && left[row - 1] == *right_char
            {
                current[column + 1] = current[column + 1].min(before_previous[column - 1] + 1);
            }
        }
        before_previous = std::mem::replace(&mut previous, current);
    }
    previous[right.len()]
}

fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || APOSTROPHES.contains(&character)
}

fn skips_chunk(chunk: &str) -> bool {
    chunk.contains("://")
        || chunk.starts_with("www.")
        || chunk.contains('@')
        || chunk.contains('/')
        || chunk.contains('\\')
        || chunk.starts_with('#')
}

fn checkable(word: &str) -> bool {
    word.chars()
        .filter(|character| character.is_alphabetic())
        .count()
        > 1
        && !word.chars().any(|character| character.is_numeric())
        && !(word.chars().all(|character| !character.is_lowercase()))
}

pub fn words(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut chunk_start = 0;
    for (index, character) in text.char_indices().chain([(text.len(), ' ')]) {
        if !character.is_whitespace() {
            continue;
        }
        let chunk = &text[chunk_start..index];
        if !chunk.is_empty() && !skips_chunk(chunk) {
            words_in_chunk(chunk, chunk_start, &mut ranges);
        }
        chunk_start = index + character.len_utf8();
    }
    ranges
}

fn words_in_chunk(chunk: &str, offset: usize, ranges: &mut Vec<Range<usize>>) {
    let mut start = None;
    for (index, character) in chunk.char_indices().chain([(chunk.len(), ' ')]) {
        match (start, is_word_char(character)) {
            (None, true) => start = Some(index),
            (Some(begin), false) => {
                start = None;
                let word = chunk[begin..index].trim_matches(APOSTROPHES.as_slice());
                if checkable(word) {
                    let begin = begin + chunk[begin..index].find(word).unwrap_or(0);
                    ranges.push(offset + begin..offset + begin + word.len());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{Speller, words};

    fn texts(text: &str) -> Vec<&str> {
        words(text).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn words_skip_links_mentions_numbers_and_acronyms() {
        assert_eq!(
            texts("See https://exampel.com, mail ada@exampel.com or #tagg: it's v2 NASA ok"),
            ["See", "mail", "or", "it's", "ok"]
        );
    }

    #[test]
    fn quotes_and_punctuation_do_not_belong_to_the_word() {
        assert_eq!(
            texts("'quoted', (word)... don’t"),
            ["quoted", "word", "don’t"]
        );
    }

    #[test]
    fn ranges_are_byte_offsets() {
        let text = "Zażółć gęślą jaźń";
        let ranges = words(text);
        assert_eq!(&text[ranges[1].clone()], "gęślą");
    }

    #[test]
    fn own_words_and_any_dictionary_accept_a_word() {
        let english = spellbook::Dictionary::new("SET UTF-8\n", "2\nhello\nworld\n").unwrap();
        let polish = spellbook::Dictionary::new("SET UTF-8\n", "1\ncześć\n").unwrap();
        let speller = Speller::new(vec![english, polish]);
        let own = HashSet::from(["rusty".to_owned()]);
        let text = "hello cześć wrold Rusty";
        let wrong: Vec<_> = speller
            .misspelled(text, &own)
            .into_iter()
            .map(|range| &text[range])
            .collect();
        assert_eq!(wrong, ["wrold"]);
        assert!(speller.suggestions("wrold").contains(&"world".to_owned()));
    }

    #[test]
    fn closer_suggestions_come_first() {
        let dictionary =
            spellbook::Dictionary::new("SET UTF-8\nTRY adeinc\n", "2\ncandida\ncandidate\n")
                .unwrap();
        let speller = Speller::new(vec![dictionary]);
        assert_eq!(
            speller.suggestions("candiate").first().map(String::as_str),
            Some("candidate")
        );
        assert_eq!(super::edit_distance(&['a', 'b'], &['b', 'a']), 1);
    }

    #[test]
    fn without_dictionaries_nothing_is_misspelled() {
        let speller = Speller::new(Vec::new());
        assert!(speller.misspelled("qwrty zxcv", &HashSet::new()).is_empty());
    }

    #[test]
    fn italian_elisions_accept_valid_stems() {
        let italian =
            spellbook::Dictionary::new("SET UTF-8\n", "3\namico\nutente\naccordo\n").unwrap();
        let speller = Speller::new(vec![italian]);
        let own = HashSet::new();
        assert!(speller.check("l'amico", &own));
        assert!(speller.check("all'utente", &own));
        assert!(speller.check("d’accordo", &own));
        assert!(!speller.check("l'amcio", &own));
    }
}
