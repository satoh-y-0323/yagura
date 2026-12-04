//! The length of a Windows command line, added up by the tests themselves
//! rather than by the product's function that builds the line.

/// The length of the command line `words` start with when none of them needs
/// quotes: each word's UTF-16 length, and one space between two words.
///
/// # Panics
///
/// Panics if `words` is empty, or a word is empty or holds a space, a tab, a
/// newline, a vertical tab or a quote, since such a word would be quoted.
#[must_use]
pub fn unquoted_line_chars(words: &[String]) -> usize {
    for word in words {
        assert!(
            !word.is_empty()
                && !word
                    .chars()
                    .any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '"')),
            "the length is added up for words that need no quotes: {word:?}"
        );
    }
    words
        .iter()
        .map(|word| word.encode_utf16().count())
        .sum::<usize>()
        + words.len()
        - 1
}
