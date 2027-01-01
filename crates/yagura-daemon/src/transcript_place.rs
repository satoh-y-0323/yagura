//! Where a window's transcript really is and what another CLI may call it:
//! the decisions, apart from the tools and the disk that answer them.
//!
//! A path is followed link by link ([`Trail`]), so that each place is judged
//! before anything reaches for it, and a path renamed for another environment
//! is taken only when it is sure to be the same file ([`renamed_path`]).

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use yagura_os::path_look::Look;
use yagura_os::program::Platform;
use yagura_protocol::{TranscriptBlock, is_reserved_device_name};

use crate::transcript::{PathForm, TranscriptPath, is_shown_path};

/// How many links are followed before a path is taken to lead nowhere, as
/// Linux itself does.
const MAX_LINKS: usize = 40;

/// The longest name of an environment.
const MAX_ENVIRONMENT_NAME_BYTES: usize = 64;

/// The environment a window's CLI was launched in, apart from the daemon's
/// own host: a WSL distribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchEnvironment {
    /// Its name, as its tools are told it.
    pub name: String,
    /// The home folder there.
    pub home: String,
}

impl LaunchEnvironment {
    /// What the `identity` tool printed: the name on the first line and the
    /// home folder, a path from `/`, on the second. `None` for anything else,
    /// a name that could be read as an option of a command included.
    #[must_use]
    pub fn printed(stdout: &[u8]) -> Option<Self> {
        let mut lines = std::str::from_utf8(stdout).ok()?.lines();
        let (Some(name), Some(home), None) = (lines.next(), lines.next(), lines.next()) else {
            return None;
        };
        Self {
            name: name.to_owned(),
            home: home.to_owned(),
        }
        .checked()
    }

    /// The environment a row or a launch record kept, held to the same rule.
    #[must_use]
    pub(crate) fn kept(text: &str) -> Option<Self> {
        serde_json::from_str::<Self>(text).ok()?.checked()
    }

    fn checked(self) -> Option<Self> {
        let named = !self.name.is_empty()
            && self.name.len() <= MAX_ENVIRONMENT_NAME_BYTES
            && !self.name.starts_with('-')
            && self
                .name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
        let at_home =
            TranscriptPath::new(&self.home).is_some_and(|home| home.form() == PathForm::Posix);
        (named && at_home).then_some(self)
    }
}

/// What the `look` tool printed, one line each: `file`, `folder`, `other` or
/// `missing`; or `link`, the link's path and what it holds. Anything else is
/// [`Look::Failed`].
#[must_use]
pub fn printed_look(stdout: &[u8]) -> Look {
    let Ok(text) = std::str::from_utf8(stdout) else {
        return Look::Failed;
    };
    let lines: Vec<&str> = text
        .strip_suffix('\n')
        .unwrap_or(text)
        .split('\n')
        .collect();
    match lines.as_slice() {
        ["file"] => Look::File,
        ["folder"] => Look::Folder,
        ["other"] => Look::Other,
        ["missing"] => Look::Missing,
        ["link", at, target] => Look::Link {
            at: (*at).to_owned(),
            target: (*target).to_owned(),
        },
        _ => Look::Failed,
    }
}

/// A path split into its root and the names below it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Parts {
    form: PathForm,
    /// `/`, or a drive as `C:\`.
    root: String,
    names: Vec<String>,
}

impl Parts {
    /// Splits `path`; `None` when it is not absolute in `form`, or is a share
    /// or a device.
    fn of(form: PathForm, path: &str) -> Option<Self> {
        match form {
            PathForm::Posix => Some(Self {
                form,
                root: "/".to_owned(),
                names: names_of(form, path.strip_prefix('/')?),
            }),
            PathForm::Windows => {
                let path = path.strip_prefix(r"\\?\").unwrap_or(path);
                let (drive, rest) = path.split_at_checked(3)?;
                let [letter, b':', b'\\' | b'/'] = drive.as_bytes() else {
                    return None;
                };
                letter.is_ascii_alphabetic().then(|| Self {
                    form,
                    root: format!("{}:\\", char::from(*letter)),
                    names: names_of(form, rest),
                })
            }
        }
    }

    fn text(&self) -> String {
        format!("{}{}", self.root, self.names.join(separator(self.form)))
    }

    /// Whether this path is `folder` or under it. Windows takes two names
    /// that differ in case alone for one.
    fn is_under(&self, folder: &Self) -> bool {
        let same = |a: &str, b: &str| match self.form {
            PathForm::Posix => a == b,
            PathForm::Windows => a.to_lowercase() == b.to_lowercase(),
        };
        self.form == folder.form
            && same(&self.root, &folder.root)
            && self.names.len() >= folder.names.len()
            && self
                .names
                .iter()
                .zip(&folder.names)
                .all(|(own, its)| same(own, its))
    }
}

fn separator(form: PathForm) -> &'static str {
    match form {
        PathForm::Posix => "/",
        PathForm::Windows => "\\",
    }
}

/// The names `rest` is made of, without the empty ones and `.`.
fn names_of(form: PathForm, rest: &str) -> Vec<String> {
    let separators: &[char] = match form {
        PathForm::Posix => &['/'],
        PathForm::Windows => &['\\', '/'],
    };
    rest.split(separators)
        .filter(|name| !name.is_empty() && *name != ".")
        .map(str::to_owned)
        .collect()
}

/// A path followed link by link to what really stands at it.
///
/// [`Self::next_path`] names the path to look at, which the caller first holds
/// against what is local, and [`Self::take`] is given the look. Nothing past a
/// link is ever named before the link was resolved.
#[derive(Debug)]
pub struct Trail {
    form: PathForm,
    root: String,
    resolved: Vec<String>,
    rest: VecDeque<String>,
    /// The path last named, and whether a `..` follows it.
    asked: Option<(Parts, bool)>,
    links: usize,
}

/// What stands at the end of a [`Trail`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrailEnd {
    /// The path with no link in it.
    pub real_path: String,
    /// Whether a link was followed on the way.
    pub linked: bool,
    /// Whether it is a folder; otherwise it is a file.
    pub is_folder: bool,
}

impl Trail {
    /// A trail from `path`; `None` when it is not absolute in `form`.
    #[must_use]
    pub fn from(form: PathForm, path: &str) -> Option<Self> {
        let parts = Parts::of(form, path)?;
        Some(Self {
            form,
            root: parts.root,
            resolved: Vec::new(),
            rest: parts.names.into(),
            asked: None,
            links: 0,
        })
    }

    /// The next path to look at.
    ///
    /// # Errors
    ///
    /// [`TranscriptBlock::NotAFile`] for a name that opens a device of Windows
    /// whatever its folder holds, [`TranscriptBlock::Unreadable`] for one it
    /// reads as another name.
    pub fn next_path(&mut self) -> Result<String, TranscriptBlock> {
        let mut names = std::mem::take(&mut self.resolved);
        let mut climbs = false;
        while let Some(name) = self.rest.pop_front() {
            if name == ".." {
                climbs = true;
                break;
            }
            if self.form == PathForm::Windows {
                if is_reserved_device_name(&name) {
                    return Err(TranscriptBlock::NotAFile);
                }
                if !windows_keeps(&name) {
                    return Err(TranscriptBlock::Unreadable);
                }
            }
            names.push(name);
        }
        let parts = Parts {
            form: self.form,
            root: self.root.clone(),
            names,
        };
        let path = parts.text();
        self.asked = Some((parts, climbs));
        Ok(path)
    }

    /// Takes what stands at the path last named: the trail's end, or `None`
    /// when it goes on.
    ///
    /// # Errors
    ///
    /// Why what was found cannot be handed over.
    pub fn take(&mut self, look: Look) -> Result<Option<TrailEnd>, TranscriptBlock> {
        let Some((mut parts, climbs)) = self.asked.take() else {
            return Err(TranscriptBlock::Unreadable);
        };
        match look {
            Look::Link { at, target } => {
                self.links += 1;
                let depth = Parts::of(self.form, &at)
                    .filter(|at| !at.names.is_empty() && parts.is_under(at))
                    .map(|at| at.names.len())
                    .filter(|_| self.links <= MAX_LINKS)
                    .ok_or(TranscriptBlock::Unreadable)?;
                let beyond = parts.names.split_off(depth);
                parts.names.pop();
                let climb = climbs.then(|| "..".to_owned());
                for name in beyond.into_iter().chain(climb).rev() {
                    self.rest.push_front(name);
                }
                self.resolved = parts.names;
                self.turn_to(&target)?;
                Ok(None)
            }
            Look::Folder if climbs => {
                parts.names.pop();
                self.resolved = parts.names;
                Ok(None)
            }
            // A file is no folder to climb out of.
            Look::File if climbs => Err(TranscriptBlock::Missing),
            Look::File | Look::Folder => Ok(Some(TrailEnd {
                real_path: parts.text(),
                linked: self.links > 0,
                is_folder: look == Look::Folder,
            })),
            Look::Other => Err(TranscriptBlock::NotAFile),
            Look::Missing => Err(TranscriptBlock::Missing),
            Look::Failed => Err(TranscriptBlock::Unreadable),
        }
    }

    /// Goes on with what a link holds.
    fn turn_to(&mut self, target: &str) -> Result<(), TranscriptBlock> {
        let names = match self.form {
            PathForm::Posix => {
                if target.starts_with('/') {
                    self.resolved.clear();
                }
                names_of(self.form, target)
            }
            PathForm::Windows => {
                let plain = [r"\\?\", r"\??\"]
                    .iter()
                    .find_map(|prefix| target.strip_prefix(prefix));
                let is_share = |path: &str| {
                    let mut start = path.bytes();
                    let separator = |byte: Option<u8>| matches!(byte, Some(b'\\' | b'/'));
                    separator(start.next()) && separator(start.next())
                };
                let names_share = match plain {
                    Some(plain) => plain
                        .get(..4)
                        .is_some_and(|start| start.eq_ignore_ascii_case(r"UNC\")),
                    None => is_share(target),
                };
                if names_share {
                    return Err(TranscriptBlock::OnNetwork);
                }
                if let Some(parts) = Parts::of(self.form, plain.unwrap_or(target)) {
                    self.root = parts.root;
                    self.resolved.clear();
                    parts.names
                } else if plain.is_some() || target.contains(':') {
                    // A volume without a drive, a path relative to a drive.
                    return Err(TranscriptBlock::Unreadable);
                } else {
                    if target.starts_with(['\\', '/']) {
                        self.resolved.clear();
                    }
                    names_of(self.form, target)
                }
            }
        };
        for name in names.into_iter().rev() {
            self.rest.push_front(name);
        }
        Ok(())
    }
}

/// Whether `path` is under `folder`, both absolute in `form`.
#[must_use]
pub fn is_under(form: PathForm, path: &str, folder: &str) -> bool {
    Parts::of(form, path)
        .zip(Parts::of(form, folder))
        .is_some_and(|(path, folder)| path.is_under(&folder))
}

/// The folder `relative`, one of a profile's `transcript_folders`, is in the
/// home folder `home`.
#[must_use]
pub fn usual_folder(form: PathForm, home: &str, relative: &str) -> Option<String> {
    let mut folder = Parts::of(form, home)?;
    folder.names.extend(names_of(PathForm::Posix, relative));
    Some(folder.text())
}

/// The path a host of `platform` reaches `original`, a file of the environment
/// `environment`, by, from what the `to_host` tool printed.
///
/// On Windows that is a path on a drive, or the share WSL gives each
/// distribution under its own name on this computer. A path one of whose
/// names Windows cannot hold, or would read as another, is not taken.
///
/// # Errors
///
/// [`TranscriptBlock::NotConvertible`] unless it is sure to be the same file.
pub fn host_path(
    platform: Platform,
    environment: &str,
    original: &str,
    stdout: &[u8],
) -> Result<String, TranscriptBlock> {
    let printed = one_line(stdout).ok_or(TranscriptBlock::NotConvertible)?;
    let form = host_form(platform);
    let rest = match platform {
        Platform::Unix => Parts::of(form, printed),
        Platform::Windows => {
            let original = Parts::of(PathForm::Posix, original);
            let holds =
                original.is_some_and(|path| path.names.iter().all(|name| windows_keeps(name)));
            if !holds {
                return Err(TranscriptBlock::NotConvertible);
            }
            wsl_share(environment, printed).or_else(|| Parts::of(form, printed))
        }
    };
    rest.filter(|converted| ends_alike(original, PathForm::Posix, converted))
        .map(|_| printed.to_owned())
        .ok_or(TranscriptBlock::NotConvertible)
}

/// The path `printed` names below WSL's share of `environment`.
fn wsl_share(environment: &str, printed: &str) -> Option<Parts> {
    [r"\\wsl.localhost\", r"\\wsl$\"].iter().find_map(|share| {
        let start = format!("{share}{environment}\\");
        let (head, rest) = printed.split_at_checked(start.len())?;
        head.eq_ignore_ascii_case(&start).then(|| Parts {
            form: PathForm::Windows,
            root: start,
            names: names_of(PathForm::Windows, rest),
        })
    })
}

/// Whether `path`, as [`host_path`] gives it, is on a drive rather than in
/// the share of an environment, which no other environment reaches.
#[must_use]
pub fn is_on_host_itself(platform: Platform, path: &str) -> bool {
    Parts::of(host_form(platform), path).is_some()
}

/// `converted`, what the profile's `convert` tool made of the host's
/// `original`, when it is sure to be the same file.
///
/// # Errors
///
/// [`TranscriptBlock::NotConvertible`] otherwise.
pub fn renamed_path(
    platform: Platform,
    original: &str,
    converted: &str,
) -> Result<String, TranscriptBlock> {
    Parts::of(PathForm::Posix, converted)
        .filter(|_| is_shown_path(converted))
        .filter(|parts| ends_alike(original, host_form(platform), parts))
        .map(|_| converted.to_owned())
        .ok_or(TranscriptBlock::NotConvertible)
}

/// The form of a path on a host of `platform`.
#[must_use]
pub fn host_form(platform: Platform) -> PathForm {
    match platform {
        Platform::Windows => PathForm::Windows,
        Platform::Unix => PathForm::Posix,
    }
}

/// Whether `original` and `converted` are made of the same names up to where
/// one of them begins: a conversion puts one root in another's place (`/mnt/c`
/// for `C:\`) and changes nothing below it.
fn ends_alike(original: &str, form: PathForm, converted: &Parts) -> bool {
    let Some(original) = Parts::of(form, original) else {
        return false;
    };
    let shared = original.names.len().min(converted.names.len());
    shared > 0
        && original
            .names
            .iter()
            .rev()
            .zip(converted.names.iter().rev())
            .all(|(own, its)| own == its)
}

/// Whether Windows can hold a file by exactly the name `name`.
fn windows_keeps(name: &str) -> bool {
    !name.contains(['<', '>', ':', '"', '\\', '|', '?', '*'])
        && !name.ends_with(['.', ' '])
        && !is_reserved_device_name(name)
}

/// The one line `stdout` holds, when it can be shown in full.
fn one_line(stdout: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(stdout).ok()?;
    let line = text.strip_suffix('\n').unwrap_or(text);
    let line = line.strip_suffix('\r').unwrap_or(line);
    is_shown_path(line).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Follows `path` over `links` (a link's path and what it holds), every
    /// other place being what `end` says, and every path named on the way.
    fn follow(
        form: PathForm,
        path: &str,
        links: &[(&str, &str)],
        end: &Look,
    ) -> (Result<TrailEnd, TranscriptBlock>, Vec<String>) {
        let mut trail = Trail::from(form, path).unwrap();
        let mut named = Vec::new();
        loop {
            let asked = match trail.next_path() {
                Ok(asked) => asked,
                Err(block) => return (Err(block), named),
            };
            let at = |link: &str| is_under(form, &asked, link);
            let first = links
                .iter()
                .filter(|(link, _)| at(link))
                .min_by_key(|(link, _)| link.len());
            let climbs = trail.asked.as_ref().is_some_and(|(_, climbs)| *climbs);
            let look = match first {
                Some((at, target)) => Look::Link {
                    at: (*at).to_owned(),
                    target: (*target).to_owned(),
                },
                None if climbs => Look::Folder,
                None => end.clone(),
            };
            named.push(asked);
            match trail.take(look) {
                Ok(Some(end)) => return (Ok(end), named),
                Ok(None) => {}
                Err(block) => return (Err(block), named),
            }
        }
    }

    fn file(real_path: &str, linked: bool) -> Result<TrailEnd, TranscriptBlock> {
        Ok(TrailEnd {
            real_path: real_path.to_owned(),
            linked,
            is_folder: false,
        })
    }

    #[test]
    fn a_path_leads_through_its_links_to_the_file_and_nothing_past_a_link_is_named_before_it() {
        use PathForm::{Posix, Windows};
        for (form, path, links, real) in [
            (Posix, "/home/a/s.jsonl", &[][..], "/home/a/s.jsonl"),
            (Posix, "/home//a/./s.jsonl", &[], "/home/a/s.jsonl"),
            (
                Posix,
                "/home/a/.claude/s.jsonl",
                &[
                    ("/home/a/.claude", "dot/claude"),
                    ("/home/a/dot", "/data/dot"),
                ],
                "/data/dot/claude/s.jsonl",
            ),
            // `..` climbs from where the folder before it really is.
            (
                Posix,
                "/a/s.jsonl",
                &[("/a", "/b/c/../d"), ("/b/c", "/x/y")],
                "/x/d/s.jsonl",
            ),
            (Posix, "/a", &[("/a", "../../s.jsonl")], "/s.jsonl"),
            (Windows, r"C:\Users\a\s.jsonl", &[], r"C:\Users\a\s.jsonl"),
            (
                Windows,
                r"\\?\c:\Users/a\s.jsonl",
                &[],
                r"c:\Users\a\s.jsonl",
            ),
            (
                Windows,
                r"C:\Users\a\.claude\s.jsonl",
                &[(r"C:\Users\a\.claude", r"\\?\D:\claude")],
                r"D:\claude\s.jsonl",
            ),
            (
                Windows,
                r"C:\Users\a\s.jsonl",
                &[(r"C:\Users\a", r"\home"), (r"C:\home", r"..\b")],
                r"C:\b\s.jsonl",
            ),
        ] {
            let (end, named) = follow(form, path, links, &Look::File);
            assert_eq!(end, file(real, !links.is_empty()), "{path}");
            assert_eq!(named.last().map(String::as_str), Some(real), "{path}");
        }
    }

    #[test]
    fn a_link_to_another_computer_is_not_followed_and_one_in_a_circle_ends() {
        use PathForm::{Posix, Windows};
        for target in [
            r"\\server\share\s.jsonl",
            "//server/share",
            r"\\?\UNC\server\share",
            r"\??\unc\server\share",
        ] {
            let path = r"C:\a\s.jsonl";
            let (end, named) = follow(Windows, path, &[(r"C:\a", target)], &Look::File);
            assert_eq!(end, Err(TranscriptBlock::OnNetwork), "{target}");
            assert_eq!(named, [path], "{target}");
        }
        for target in [r"\??\Volume{0}\", "D:relative"] {
            let (end, _) = follow(Windows, r"C:\a\s", &[(r"C:\a", target)], &Look::File);
            assert_eq!(end, Err(TranscriptBlock::Unreadable), "{target}");
        }
        let (end, named) = follow(Posix, "/a", &[("/a", "/b"), ("/b", "/a")], &Look::File);
        assert_eq!(end, Err(TranscriptBlock::Unreadable));
        assert_eq!(named.len(), MAX_LINKS + 1);
    }

    #[test]
    fn only_a_file_ends_a_path_as_one() {
        use PathForm::{Posix, Windows};
        for (look, block) in [
            (Look::Missing, TranscriptBlock::Missing),
            (Look::Other, TranscriptBlock::NotAFile),
            (Look::Failed, TranscriptBlock::Unreadable),
        ] {
            assert_eq!(follow(Posix, "/a/s", &[], &look).0, Err(block), "{look:?}");
        }
        let (end, _) = follow(Posix, "/a", &[], &Look::Folder);
        assert!(end.unwrap().is_folder);
        // A device of Windows, whatever its folder holds; a file elsewhere.
        let (end, named) = follow(Windows, r"C:\a\NUL.jsonl", &[], &Look::File);
        assert_eq!((end, named.len()), (Err(TranscriptBlock::NotAFile), 0));
        assert!(follow(Posix, "/a/NUL.jsonl", &[], &Look::File).0.is_ok());
        // What the look answers must be about the path it was asked for.
        let mut trail = Trail::from(Posix, "/a/s").unwrap();
        trail.next_path().unwrap();
        let elsewhere = Look::Link {
            at: "/b".to_owned(),
            target: "/c".to_owned(),
        };
        assert_eq!(trail.take(elsewhere), Err(TranscriptBlock::Unreadable));
    }

    #[test]
    fn a_path_is_inside_a_folder_by_whole_names_and_by_the_rule_of_its_host() {
        use PathForm::{Posix, Windows};
        let usual = |form, home| usual_folder(form, home, ".claude/projects").unwrap();
        let (posix, windows) = (usual(Posix, "/home/a/"), usual(Windows, r"C:\Users\A"));
        assert_eq!(windows, r"C:\Users\A\.claude\projects");
        for (form, path, folder, inside) in [
            (Posix, "/home/a/.claude/projects/p/s", &posix, true),
            (Posix, "/home/a/.claude/projects-2/s", &posix, false),
            (Posix, "/home/A/.claude/projects/s", &posix, false),
            (Windows, r"c:\users\a\.CLAUDE\projects\s", &windows, true),
            (Windows, r"D:\Users\A\.claude\projects\s", &windows, false),
        ] {
            assert_eq!(is_under(form, path, folder), inside, "{path}");
        }
    }

    #[test]
    fn a_file_of_a_distribution_is_named_for_windows_only_when_it_is_sure_to_be_the_same() {
        let windows = |original: &str, printed: &str| {
            host_path(Platform::Windows, "Ubuntu", original, printed.as_bytes()).ok()
        };
        for (original, printed) in [
            ("/home/a/s.jsonl", r"\\wsl.localhost\Ubuntu\home\a\s.jsonl"),
            ("/home/a/s.jsonl", r"\\wsl$\Ubuntu\home\a\s.jsonl"),
            ("/mnt/c/Users/a/s.jsonl", r"C:\Users\a\s.jsonl"),
        ] {
            assert_eq!(windows(original, printed).as_deref(), Some(printed));
            let line = format!("{printed}\r\n");
            assert_eq!(windows(original, &line).as_deref(), Some(printed));
        }
        for (what, original, printed) in [
            (
                "another distribution",
                "/a/s",
                r"\\wsl.localhost\Debian\a\s",
            ),
            ("a server", "/a/s", r"\\server\Ubuntu\a\s"),
            ("another name", "/a/s", r"\\wsl.localhost\Ubuntu\a\t"),
            ("another folder", "/a/s", r"\\wsl.localhost\Ubuntu\b\s"),
            (
                "a name with a colon",
                "/a/b:c",
                r"\\wsl.localhost\Ubuntu\a\b:c",
            ),
            (
                "a name with a backslash",
                r"/a/b\s",
                r"\\wsl.localhost\Ubuntu\a\b\s",
            ),
            (
                "a name ending in a dot",
                "/a./s",
                r"\\wsl.localhost\Ubuntu\a.\s",
            ),
            (
                "a name ending in a space",
                "/a /s",
                r"\\wsl.localhost\Ubuntu\a \s",
            ),
            ("a device's name", "/a/nul", r"\\wsl.localhost\Ubuntu\a\nul"),
            ("a Linux path", "/a/s", "/a/s"),
            ("no line", "/a/s", ""),
            ("two lines", "/a/s", "C:\\a\\s\nC:\\a\\s"),
        ] {
            assert_eq!(windows(original, printed), None, "{what}");
        }
        for (path, own) in [(r"C:\a\s", true), (r"\\wsl.localhost\Ubuntu\a\s", false)] {
            assert_eq!(is_on_host_itself(Platform::Windows, path), own, "{path}");
        }
    }

    #[test]
    fn a_file_of_windows_is_named_for_a_distribution_only_by_the_same_names() {
        let original = r"C:\Users\a b\s.jsonl";
        let renamed = |converted: &str| renamed_path(Platform::Windows, original, converted).ok();
        for same in ["/mnt/c/Users/a b/s.jsonl", "/c/Users/a b/s.jsonl"] {
            assert_eq!(renamed(same).as_deref(), Some(same));
        }
        for other in ["/mnt/c/Users/b/s.jsonl", "/mnt/c", "Users/a b/s.jsonl", "/"] {
            assert_eq!(renamed(other), None, "{other}");
        }
    }

    #[test]
    fn what_a_tool_prints_is_read_in_full_or_not_at_all() {
        let environment = |text: &str| LaunchEnvironment::printed(text.as_bytes());
        assert_eq!(
            environment("Ubuntu-24.04\n/home/a\n"),
            Some(LaunchEnvironment {
                name: "Ubuntu-24.04".to_owned(),
                home: "/home/a".to_owned()
            })
        );
        for broken in [
            "",
            "\n/home/a\n",
            "Ubuntu\n",
            "Ubuntu\nhome\n",
            "Ubuntu\n/home/a\nmore\n",
            "--shutdown\n/home/a\n",
            "Ubuntu x\n/home/a\n",
        ] {
            assert_eq!(environment(broken), None, "{broken:?}");
        }
        assert_eq!(
            LaunchEnvironment::kept(r#"{"name":"-d","home":"/h"}"#),
            None
        );

        for (printed, look) in [
            ("file\n", Look::File),
            ("folder\n", Look::Folder),
            ("other\n", Look::Other),
            ("missing\n", Look::Missing),
            (
                "link\n/a\n../b\n",
                Look::Link {
                    at: "/a".to_owned(),
                    target: "../b".to_owned(),
                },
            ),
            ("", Look::Failed),
            ("file\nfile\n", Look::Failed),
            // A target that holds a line break cannot be told from more output.
            ("link\n/a\nb\nc\n", Look::Failed),
        ] {
            assert_eq!(printed_look(printed.as_bytes()), look, "{printed:?}");
        }
    }
}
