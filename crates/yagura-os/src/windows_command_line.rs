//! The command line a Windows start hands `CreateProcessW`, built by one set of
//! rules on every host, so the length a launch is judged by is the length of
//! the line it starts with.

/// The longest command line `CreateProcessW` starts, in UTF-16 units without
/// its terminating NUL.
pub(crate) const CREATE_PROCESS_LINE_MAX: usize = 32_766;

/// The longest command line the command interpreter reads, its own path
/// included, in UTF-16 units without its terminating NUL.
pub(crate) const CMD_LINE_MAX: usize = 8_191;

/// Whether `word` is quoted on a command line: empty, or holding whitespace
/// or a quote.
pub(crate) fn needs_quoting(word: &[u16]) -> bool {
    word.is_empty()
        || word
            .iter()
            .any(|&unit| b" \t\n\x0b\"".map(u16::from).contains(&unit))
}

/// The command line of `words`, one space between two of them, each quoted
/// so the child's C runtime splits the line back into exactly these words.
/// No terminating NUL; a word holding a NUL is the caller's to refuse.
pub(crate) fn command_line<W: AsRef<[u16]>>(words: impl IntoIterator<Item = W>) -> Vec<u16> {
    let mut line = Vec::new();
    for (index, word) in words.into_iter().enumerate() {
        if index > 0 {
            line.push(u16::from(b' '));
        }
        append_quoted(word.as_ref(), &mut line);
    }
    line
}

/// Appends `word` by the `CommandLineToArgvW` rules: quoted only when
/// [`needs_quoting`], with backslashes doubled before a quote and at the end
/// of a quoted word.
fn append_quoted(word: &[u16], line: &mut Vec<u16>) {
    if !needs_quoting(word) {
        line.extend_from_slice(word);
        return;
    }
    let quote = u16::from(b'"');
    let backslash = u16::from(b'\\');
    line.push(quote);
    let mut backslashes = 0usize;
    for &unit in word {
        if unit == backslash {
            backslashes += 1;
            continue;
        }
        let repeat = if unit == quote {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        line.extend(std::iter::repeat_n(backslash, repeat));
        line.push(unit);
        backslashes = 0;
    }
    line.extend(std::iter::repeat_n(backslash, backslashes * 2));
    line.push(quote);
}
