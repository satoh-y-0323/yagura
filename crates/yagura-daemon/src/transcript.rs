//! Where a window's CLI keeps the transcript of its conversation, as a hook
//! of it says.
//!
//! The daemon keeps the path and never opens the file: the window's CLI may
//! run in another environment, where the path means nothing on this host.

use std::fmt;

use yagura_protocol::is_forbidden_label_char;

/// The longest path kept, in bytes: the longest one Linux opens.
pub const MAX_TRANSCRIPT_PATH_BYTES: usize = 4096;

/// How a path is written, which tells the environment it is a path of: a CLI
/// run in WSL names a POSIX path to a daemon on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathForm {
    /// From the root `/`.
    Posix,
    /// From a drive (`C:\`, `C:/`, `\\?\C:\`).
    Windows,
}

impl PathForm {
    /// The form `path` is absolute in, whatever this host's own is. `None` for
    /// any other: a relative path, one relative to a drive (`C:x`, `\x`), one
    /// written as a share (`\\server\`, `//server/`) or a device (`\\.\`), with
    /// either separator, one with a `..` part, and one from a drive with
    /// another `:`, which no name of a file there has.
    fn of(path: &str) -> Option<Self> {
        let (form, separators): (Self, &[char]) = match path.as_bytes() {
            [b'/', b'/' | b'\\', ..] => return None,
            [b'/', ..] => (Self::Posix, &['/']),
            [drive, b':', b'\\' | b'/', ..]
            | [b'\\', b'\\', b'?', b'\\', drive, b':', b'\\', ..]
                if drive.is_ascii_alphabetic() =>
            {
                (Self::Windows, &['\\', '/'])
            }
            _ => return None,
        };
        let climbs = path.split(separators).any(|part| part == "..");
        let names_stream = form == Self::Windows && path.matches(':').count() > 1;
        (!climbs && !names_stream).then_some(form)
    }
}

/// The path of a transcript, as the CLI wrote it. Its `Debug` form leaves the
/// path out, so no log line carries it.
#[derive(Clone, PartialEq, Eq)]
pub struct TranscriptPath {
    path: String,
    form: PathForm,
}

impl TranscriptPath {
    /// `candidate` when it is absolute in one of the [`PathForm`]s, has at
    /// most [`MAX_TRANSCRIPT_PATH_BYTES`] and no character that is a control,
    /// reorders the text around it or is not seen. `None` otherwise: a path
    /// that was cut or cleaned would name another file.
    #[must_use]
    pub fn new(candidate: &str) -> Option<Self> {
        if !is_shown_path(candidate) {
            return None;
        }
        Some(Self {
            form: PathForm::of(candidate)?,
            path: candidate.to_owned(),
        })
    }

    /// The path, character for character as the CLI wrote it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.path
    }

    /// How the path is written.
    #[must_use]
    pub fn form(&self) -> PathForm {
        self.form
    }
}

impl fmt::Debug for TranscriptPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranscriptPath")
            .field("form", &self.form)
            .finish_non_exhaustive()
    }
}

/// Whether `path` can be shown in full: at most [`MAX_TRANSCRIPT_PATH_BYTES`]
/// and no character that is not seen or changes how the others are.
pub(crate) fn is_shown_path(path: &str) -> bool {
    path.len() <= MAX_TRANSCRIPT_PATH_BYTES && !path.chars().any(is_hidden)
}

/// Whether `ch` may not be in a transcript's path: what no label may have, and
/// the characters a label may have though they are drawn as nothing (Unicode's
/// `Default_Ignorable_Code_Point`, the annotation marks, the format controls of
/// Egyptian hieroglyphs and the blank braille pattern), since a path is shown
/// to be told from another, not to be read as a language.
fn is_hidden(ch: char) -> bool {
    is_forbidden_label_char(ch)
        || matches!(ch,
            '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{2800}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
        )
}

#[cfg(test)]
mod tests {
    use super::{MAX_TRANSCRIPT_PATH_BYTES, PathForm, TranscriptPath};

    #[test]
    fn an_absolute_path_of_either_form_is_kept_as_it_is_with_its_form() {
        for (path, form) in [
            ("/home/someone/.claude/projects/-p/s.jsonl", PathForm::Posix),
            ("/home/some one/会話/é/..s/s.jsonl", PathForm::Posix),
            (r"/home/someone/a\..\b.jsonl", PathForm::Posix),
            (r"C:\Users\someone\.codex\s.jsonl", PathForm::Windows),
            ("c:/Users/someone/s.jsonl", PathForm::Windows),
            (r"\\?\C:\Users\someone\s.jsonl", PathForm::Windows),
        ] {
            let kept = TranscriptPath::new(path).unwrap_or_else(|| panic!("{path} is absolute"));
            assert_eq!((kept.as_str(), kept.form()), (path, form));
            assert!(
                !format!("{kept:?}").contains("someone") && !format!("{kept:?}").contains("jsonl"),
                "the debug form says where: {kept:?}"
            );
        }
    }

    #[test]
    fn a_path_from_neither_the_root_nor_a_drive_or_that_climbs_is_not_kept() {
        for path in [
            "",
            "s.jsonl",
            "./s.jsonl",
            "~/s.jsonl",
            " /home/someone/s.jsonl",
            "C:",
            "C:s.jsonl",
            r"\Users\someone\s.jsonl",
            r"\\",
            r"\\\server\s.jsonl",
            r"\\server\home\s.jsonl",
            r"\\?\UNC\server\home\s.jsonl",
            "//server/home/s.jsonl",
            r"\\.\pipe\s",
            r"\\.\C:\s.jsonl",
            "//./pipe/s",
            "//?/C:/s.jsonl",
            r"/\server\home\s.jsonl",
            r"/\.\pipe\s",
            r"/\?\C:\s.jsonl",
            r"C:\Users\s.jsonl:x",
            r"\\?\C:\Users\s.jsonl:x",
            r"\\?\pipe\s",
            r"\\?\C:",
            r"\\?\C:s.jsonl",
            "/home/someone/../s.jsonl",
            "/..",
            r"C:\Users\..\s.jsonl",
            r"C:\Users/..\s.jsonl",
            "C:/Users/someone/..",
            r"\\?\C:\Users\..\s.jsonl",
            "1:/s.jsonl",
            "file:///home/someone/s.jsonl",
        ] {
            assert_eq!(TranscriptPath::new(path), None, "{path:?}");
        }
    }

    #[test]
    fn a_path_is_kept_up_to_the_limit_in_bytes_and_never_cut() {
        let of_bytes = |bytes: usize| format!("/é{}", "x".repeat(bytes - "/é".len()));
        let longest = of_bytes(MAX_TRANSCRIPT_PATH_BYTES);
        assert_eq!(longest.len(), MAX_TRANSCRIPT_PATH_BYTES);
        assert_eq!(
            TranscriptPath::new(&longest)
                .as_ref()
                .map(TranscriptPath::as_str),
            Some(longest.as_str())
        );
        assert_eq!(
            TranscriptPath::new(&of_bytes(MAX_TRANSCRIPT_PATH_BYTES + 1)),
            None
        );
    }

    #[test]
    fn a_path_with_a_control_a_reordering_or_an_unseen_character_is_not_kept() {
        for ch in [
            '\0',
            '\n',
            '\u{1B}',
            '\u{7F}',
            '\u{85}',
            '\u{AD}',
            '\u{34F}',
            '\u{61C}',
            '\u{115F}',
            '\u{17B4}',
            '\u{180E}',
            '\u{200B}',
            '\u{200C}',
            '\u{200D}',
            '\u{200E}',
            '\u{200F}',
            '\u{2028}',
            '\u{2029}',
            '\u{202A}',
            '\u{202E}',
            '\u{2060}',
            '\u{2066}',
            '\u{2069}',
            '\u{206F}',
            '\u{2800}',
            '\u{3164}',
            '\u{FE0F}',
            '\u{FEFF}',
            '\u{FFA0}',
            '\u{FFF9}',
            '\u{13430}',
            '\u{1343F}',
            '\u{1D173}',
            '\u{E0001}',
            '\u{E0100}',
        ] {
            for path in [format!("/home/{ch}/s.jsonl"), format!("/home/s.jsonl{ch}")] {
                assert_eq!(TranscriptPath::new(&path), None, "{path:?}");
            }
        }
    }
}
