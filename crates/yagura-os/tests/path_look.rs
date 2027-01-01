#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! What [`yagura_os::path_look`] tells of real files, folders and links.

use yagura_os::path_look::{LocalPlaces, Look, look_at};
use yagura_test_support::paths::{TempDir, strip_extended_length_prefix};

fn text(path: &std::path::Path) -> String {
    path.to_str().expect("a fixture path is UTF-8").to_owned()
}

#[test]
fn a_path_is_told_by_what_stands_at_it_and_this_computers_own_files_are_local() {
    let dir = TempDir::new("yagura-os", "path-look");
    // The temporary folder may itself be reached through a link.
    let root = strip_extended_length_prefix(&dir.path().canonicalize().unwrap());
    std::fs::create_dir(root.join("folder")).unwrap();
    let file = root.join("folder").join("s.jsonl");
    std::fs::write(&file, "{}").unwrap();

    for (path, look) in [
        (file.clone(), Look::File),
        (root.join("folder"), Look::Folder),
        (root.join("folder").join("other"), Look::Missing),
        // A file is no folder to go on in.
        (file.join("below"), Look::Missing),
    ] {
        assert_eq!(look_at(&text(&path)), look, "{}", path.display());
    }
    assert!(LocalPlaces::read().holds(&text(&file)));
}

#[cfg(unix)]
#[test]
fn the_first_link_on_the_way_is_told_and_not_followed_and_a_device_is_no_file() {
    let dir = TempDir::new("yagura-os", "path-look-link");
    let root = dir.path().canonicalize().unwrap();
    let link = root.join("link");
    // Nothing is there, which a look that follows the link would answer.
    std::os::unix::fs::symlink("../gone/away", &link).unwrap();

    for path in [link.clone(), link.join("s.jsonl")] {
        assert_eq!(
            look_at(&text(&path)),
            Look::Link {
                at: text(&link),
                target: "../gone/away".to_owned()
            },
            "{}",
            path.display()
        );
    }
    assert_eq!(look_at("/dev/null"), Look::Other);
}
