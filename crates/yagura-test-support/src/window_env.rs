//! The environment a test removes from a door or a relay it starts as a child
//! outside any window.

use yagura_protocol::WINDOW_MARK_ENV_VARS;

/// Variables removed from a door's or a relay's environment before the
/// test's own are set, so no ambient value of the test runner (a window's
/// marks when it runs inside a yagura window, or a developer's
/// `YAGURA_INSTANCE=dev`) changes which daemon the child dials, which window
/// it names, or which side it thinks it runs on.
const AMBIENT_WINDOW_ENV: [&str; WINDOW_MARK_ENV_VARS.len() + 1] = {
    let mut names = [""; WINDOW_MARK_ENV_VARS.len() + 1];
    let mut i = 0;
    while i < WINDOW_MARK_ENV_VARS.len() {
        names[i] = WINDOW_MARK_ENV_VARS[i];
        i += 1;
    }
    names[i] = "YAGURA_STORE_DB";
    names
};

/// Removes [`AMBIENT_WINDOW_ENV`] from `command`'s environment; the test's own
/// environment is not changed.
pub fn scrub(command: &mut std::process::Command) {
    for name in AMBIENT_WINDOW_ENV {
        command.env_remove(name);
    }
}
