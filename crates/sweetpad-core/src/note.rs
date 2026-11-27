//! Note-level helpers: titles and line endings.

use serde::{Deserialize, Serialize};

/// Longest title shown for a note, in characters.
pub const TITLE_MAX_CHARS: usize = 60;

/// The note's title: its first non-blank line, trimmed and cut to 60 characters.
pub fn title_from_content(content: &str) -> String {
    content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(TITLE_MAX_CHARS).collect())
        .unwrap_or_else(|| "Untitled".to_string())
}

/// Line ending a linked text file is written with. New files use CRLF (Windows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    Lf,
    #[default]
    Crlf,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_from_content_table() {
        let long = "é".repeat(80);
        let long_cut = "é".repeat(60);
        let cases: &[(&str, &str)] = &[
            ("", "Untitled"),
            ("\n\n  \n", "Untitled"),
            ("  hello \nworld", "hello"),
            ("\n\nsecond", "second"),
            (&long, &long_cut),
            ("🙂 hi", "🙂 hi"),
            ("\t tabbed\t", "tabbed"),
        ];
        for (input, want) in cases {
            assert_eq!(title_from_content(input), *want, "input {input:?}");
        }
    }

    #[test]
    fn line_ending_defaults_to_crlf_and_serializes_lowercase() {
        assert_eq!(LineEnding::default(), LineEnding::Crlf);
        assert_eq!(serde_json::to_string(&LineEnding::Lf).unwrap(), "\"lf\"");
    }
}
