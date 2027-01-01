#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! What [`yagura_os::path_look`] tells of real files, folders and links.

use yagura_os::path_look::{LocalPlaces, Look, look_at, spelled_out};
use yagura_test_support::paths::{TempDir, link_folder, strip_extended_length_prefix};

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

#[test]
fn a_folder_that_is_a_link_is_told_with_where_it_leads_and_not_gone_through() {
    let dir = TempDir::new("yagura-os", "path-look-folder-link");
    let root = strip_extended_length_prefix(&dir.path().canonicalize().unwrap());
    let (folder, link) = (root.join("folder"), root.join("link"));
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("s.jsonl"), "{}").unwrap();
    link_folder(&folder, &link);

    for path in [link.clone(), link.join("s.jsonl")] {
        let Look::Link { at, target } = look_at(&text(&path)) else {
            panic!("{} is no link", path.display());
        };
        assert_eq!(at, text(&link));
        let target = strip_extended_length_prefix(std::path::Path::new(&target));
        assert_eq!(target, folder, "{}", path.display());
    }
}

#[test]
fn a_path_is_spelled_out_as_its_folders_list_it() {
    let dir = TempDir::new("yagura-os", "path-look-spelled-out");
    let root = strip_extended_length_prefix(&dir.path().canonicalize().unwrap());
    let long = root.join("a folder of a long name");
    std::fs::create_dir(&long).unwrap();
    assert_eq!(spelled_out(text(&long)), text(&long));
    assert_eq!(
        spelled_out(text(&root.join("gone"))),
        text(&root.join("gone"))
    );
    // A volume may be set to make no short names; then nothing is there.
    #[cfg(windows)]
    if root.join("AFOLDE~1").exists() {
        assert_eq!(spelled_out(text(&root.join("AFOLDE~1"))), text(&long));
    }
}

/// Skips, and says so, on a volume set to make no short names.
#[cfg(windows)]
#[test]
fn a_path_longer_than_260_characters_is_spelled_out_too() {
    let dir = TempDir::new("yagura-os", "path-look-long");
    let root = dir.path().canonicalize().unwrap();
    let below = |first: &str| {
        let parts = [first, &"a".repeat(120), &"b".repeat(120), "s.jsonl"];
        parts
            .iter()
            .fold(root.clone(), |path, part| path.join(part))
    };
    let long = below("a folder of a long name");
    std::fs::create_dir_all(long.parent().unwrap()).unwrap();
    std::fs::write(&long, "{}").unwrap();
    if !root.join("AFOLDE~1").exists() {
        eprintln!("skipped: this volume makes no short names");
        return;
    }

    let (short, long) = (below("AFOLDE~1"), text(&long));
    let plain = |path: &std::path::Path| text(&strip_extended_length_prefix(path));
    assert!(plain(&short).len() > 260);
    assert_eq!(
        spelled_out(plain(&short)),
        plain(std::path::Path::new(&long))
    );
    assert_eq!(
        spelled_out(text(&short)),
        long,
        "a prefix that was there stays"
    );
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
