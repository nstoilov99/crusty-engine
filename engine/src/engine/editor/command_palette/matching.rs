//! Loose matching: a few letters of a name find it.

/// How well a word is in a text. The first one is the best.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Match {
    Whole,
    Start,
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
            match (at, is_start) {
                (0, _) if word.len() == text.len() => Match::Whole,
                (0, _) => Match::Start,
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
        if found <= Match::WordStart {
            break;
        }
    }
    best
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
    fn the_best_place_of_a_word_counts() {
        use Match::*;
        for (word, text, found) in [
            ("save scene", "save scene", Some(Whole)),
            ("save", "save scene", Some(Start)),
            ("scene", "save scene", Some(WordStart)),
            ("hop", "duck_hop.curve", Some(WordStart)),
            ("cene", "save scene", Some(Inside)),
            ("bar", "crowbar bar", Some(WordStart)),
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
