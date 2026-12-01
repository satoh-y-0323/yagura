#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: the location `themes_file_path` names is the file
//! `load_themes` reads, so a user who writes there gets their themes.

use yagura_gui::themes::{load_themes, themes_file_path};
use yagura_test_support::paths::TempDir;

const TEMP_DIR_PREFIX: &str = "yagura-themes-file";

#[test]
fn themes_file_path_names_the_file_load_themes_reads() {
    let dir = TempDir::new(TEMP_DIR_PREFIX, "themes");
    let path = themes_file_path(dir.path());
    assert_eq!(path.parent(), Some(dir.path()));

    std::fs::write(&path, "[themes.dusk]\nbg = \"#101010\"\n").expect("write themes file");

    let loaded = load_themes(dir.path());
    assert_eq!(loaded.failure, None);
    assert!(loaded.themes.contains_key("dusk"));
}
