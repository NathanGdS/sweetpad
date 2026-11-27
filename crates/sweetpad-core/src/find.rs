//! Finding text in a note.

use std::ops::Range;

/// Non-overlapping matches of `needle`, left to right, as byte ranges into `haystack`.
/// Case-insensitive matching folds each char with `to_lowercase`, so ranges always cover
/// whole chars of the original text even when lowercasing changes byte lengths.
pub fn find_all(haystack: &str, needle: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        return haystack
            .match_indices(needle)
            .map(|(i, m)| i..i + m.len())
            .collect();
    }
    let folded: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let mut matches = Vec::new();
    let mut i = 0;
    while i < haystack.len() {
        if let Some(end) = folded_match_end(&haystack[i..], &folded) {
            matches.push(i..i + end);
            i += end;
        } else {
            i += haystack[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    matches
}

/// Byte length of the prefix of `text` whose lowercase equals `folded`, if any.
fn folded_match_end(text: &str, folded: &[char]) -> Option<usize> {
    let mut k = 0;
    for (j, c) in text.char_indices() {
        for lower in c.to_lowercase() {
            if folded.get(k) != Some(&lower) {
                return None;
            }
            k += 1;
        }
        if k == folded.len() {
            return Some(j + c.len_utf8());
        }
    }
    None
}

/// Index of the first match starting after `from`, wrapping to the first match.
pub fn next_match(matches: &[Range<usize>], from: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(matches.iter().position(|m| m.start > from).unwrap_or(0))
}

/// Index of the last match starting before `from`, wrapping to the last match.
pub fn prev_match(matches: &[Range<usize>], from: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(
        matches
            .iter()
            .rposition(|m| m.start < from)
            .unwrap_or(matches.len() - 1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_case_insensitive_by_default() {
        assert_eq!(
            find_all("Foo foo FOO", "foo", false),
            vec![0..3, 4..7, 8..11]
        );
    }

    #[test]
    fn case_sensitive() {
        assert_eq!(find_all("Foo foo FOO", "foo", true), vec![4..7]);
    }

    #[test]
    fn non_overlapping() {
        assert_eq!(find_all("aaaa", "aa", true), vec![0..2, 2..4]);
    }

    #[test]
    fn empty_needle_finds_nothing() {
        assert!(find_all("abc", "", false).is_empty());
    }

    #[test]
    fn unicode_ranges_are_valid() {
        let text = "ÉCOLE école";
        let matches = find_all(text, "école", false);
        assert_eq!(matches.len(), 2);
        assert_eq!(&text[matches[0].clone()], "ÉCOLE");
        assert_eq!(&text[matches[1].clone()], "école");
    }

    #[test]
    fn next_and_prev_wrap() {
        let m = vec![0..1, 5..6, 9..10];
        assert_eq!(
            next_match(&m, 0),
            Some(1),
            "strictly after the caret's match start"
        );
        assert_eq!(next_match(&m, 3), Some(1));
        assert_eq!(next_match(&m, 9), Some(0), "wraps to the first");
        assert_eq!(prev_match(&m, 5), Some(0));
        assert_eq!(prev_match(&m, 0), Some(2), "wraps to the last");
        assert_eq!(next_match(&[], 0), None);
        assert_eq!(prev_match(&[], 0), None);
    }
}
