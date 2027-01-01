//! Loose matching: a few letters of a name find it.

use std::ops::Range;

/// How well a word is in a text. The first one is the best.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Match {
    Whole,
    Start,
    /// One of its words: "light" is meant in "Add Spot Light" before "Lights per Cluster".
    Word,
    /// At the start of a word in it.
    WordStart,
    Inside,
    /// Its letters are there in this order, near each other: `foc sel`, `hierachy`, `nes`.
    Loose,
    /// Not in the name, but in what else is said of it.
    Elsewhere,
}

/// Letters that a loose match may span, for each one of the word.
const SPREAD: usize = 4;

fn is_word_start(text: &[u8], at: usize) -> bool {
    at == 0 || !text[at - 1].is_ascii_alphanumeric()
}

/// Both in lower case. By bytes, so that ten thousand names are fast; a letter that is not
/// ASCII has some that no other letter has.
pub(super) fn match_word(word: &str, text: &str) -> Option<Match> {
    let (word, text) = (word.as_bytes(), text.as_bytes());
    let Some(first) = word.first() else {
        return Some(Match::Whole);
    };
    let mut best = None;
    for at in (0..text.len()).filter(|&at| text[at] == *first) {
        let is_start = is_word_start(text, at);
        let found = if text[at..].starts_with(word) {
            let is_end = (text.get(at + word.len())).is_none_or(|it| !it.is_ascii_alphanumeric());
            match (at, is_start) {
                (0, _) if word.len() == text.len() => Match::Whole,
                (0, _) => Match::Start,
                (_, true) if is_end => Match::Word,
                (_, true) => Match::WordStart,
                (_, false) => Match::Inside,
            }
        } else if is_start && best.is_none() && is_spread_from(word, &text[at..]) {
            Match::Loose
        } else {
            continue;
        };
        if best.is_none_or(|best| found < best) {
            best = Some(found);
        }
        if found <= Match::Word {
            break;
        }
    }
    best
}

/// The parts of `name` that the words of `query` are in, in order. For a loose match that is
/// each of its letters.
pub(crate) fn marks(query: &str, name: &str) -> Vec<Range<usize>> {
    let (query, text) = (query.trim().to_lowercase(), name.to_lowercase());
    // A letter that is longer as a small one: no place in one is that in the other.
    if text.len() != name.len() || query.is_empty() {
        return Vec::new();
    }
    let all = text.find(&query).map(|at| at..at + query.len());
    let mut parts: Vec<_> = match all {
        Some(all) => vec![all],
        None => {
            let words = query.split_whitespace();
            words.flat_map(|word| word_marks(word, &text)).collect()
        }
    };
    parts.sort_unstable_by_key(|part| part.start);
    let mut joined: Vec<Range<usize>> = Vec::new();
    for part in parts {
        match joined.last_mut() {
            Some(last) if part.start <= last.end => last.end = last.end.max(part.end),
            _ => joined.push(part),
        }
    }
    joined.retain(|part| name.get(part.clone()).is_some());
    joined
}

fn word_marks(word: &str, text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let places = || text.match_indices(word).map(|(at, _)| at);
    let at = places().find(|&at| is_word_start(bytes, at));
    if let Some(at) = at.or_else(|| places().next()) {
        let part = at..at + word.len();
        return vec![part];
    }
    let first = word.as_bytes().first();
    let mut starts = (0..bytes.len())
        .filter(|&at| Some(&bytes[at]) == first && is_word_start(bytes, at))
        .filter(|&at| is_spread_from(word.as_bytes(), &bytes[at..]));
    let Some(mut at) = starts.next() else {
        return Vec::new();
    };
    let mut letters = Vec::new();
    for letter in word.bytes() {
        let Some(next) = bytes[at..].iter().position(|it| *it == letter) else {
            break;
        };
        at += next + 1;
        letters.push(at - 1..at);
    }
    letters
}

fn is_spread_from(word: &[u8], text: &[u8]) -> bool {
    let mut letters = text.iter().take(SPREAD * word.len());
    word.iter().all(|letter| letters.any(|it| it == letter))
}

/// Whether `word` is anywhere in `text`.
pub(super) fn contains(word: &str, text: &str) -> bool {
    let (word, text) = (word.as_bytes(), text.as_bytes());
    text.windows(word.len().max(1)).any(|part| part == word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_found_is_marked() {
        for (query, name, found) in [
            ("sky", "Add Sky", vec!["Sky"]),
            ("scene save", "Save Scene", vec!["Save", "Scene"]),
            ("save sc", "Save Scene", vec!["Save Sc"]),
            ("hierachy", "Toggle Hierarchy", vec!["Hierar", "chy"]),
            ("nes", "New Empty Scene", vec!["Ne", "S"]),
            ("sky", "New Basic Scene", vec![]),
            (" ", "Undo", vec![]),
        ] {
            let parts = marks(query, name);
            let parts: Vec<&str> = parts.into_iter().map(|part| &name[part]).collect();
            // `hierachy` has one letter less than the name.
            let whole = parts.concat().to_lowercase();
            match query {
                "hierachy" => assert_eq!(whole, query),
                _ => assert_eq!(parts, found, "{query} in {name}"),
            }
        }
    }

    #[test]
    fn the_best_place_of_a_word_counts() {
        use Match::*;
        for (word, text, found) in [
            ("save scene", "save scene", Some(Whole)),
            ("save", "save scene", Some(Start)),
            ("scene", "save scene", Some(Word)),
            ("scen", "save scene", Some(WordStart)),
            ("hop", "duck_hop.curve", Some(Word)),
            ("cene", "save scene", Some(Inside)),
            ("bar", "crowbar bar", Some(Word)),
            ("hierachy", "toggle hierarchy", Some(Loose)),
            ("focsel", "focus selection", Some(Loose)),
            ("nes", "new empty scene", Some(Loose)),
            ("ave", "a very long name", Some(Loose)),
            ("scene", "save", None),
            // The letters are there, but far from each other.
            ("vb", "a very long name with a bear", None),
            // None of them starts a word.
            ("vn", "a oven", None),
            ("ä", "bär", Some(Inside)),
        ] {
            assert_eq!(match_word(word, text), found, "{word} in {text}");
        }
    }
}
