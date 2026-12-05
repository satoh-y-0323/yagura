//! Builds `ClientMessage::OpenWindowFromProfile` for tests.
//!
//! The wire variant cannot take `..Default::default()`, so every test that
//! wrote the variant out had to name every field. A test names only the
//! fields it decides here; a field added to the variant is added in one place.

use yagura_protocol::{ClientMessage, OnNameTaken};

/// The fields of `ClientMessage::OpenWindowFromProfile`, all defaulted.
#[derive(Default)]
pub struct OpenRequest {
    pub profile: Option<String>,
    pub role: Option<String>,
    pub cwd: Option<String>,
    pub name: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub on_name_taken: OnNameTaken,
}

impl OpenRequest {
    /// A request that opens `profile` and decides nothing else.
    pub fn profile(profile: impl Into<String>) -> Self {
        Self {
            profile: Some(profile.into()),
            ..Self::default()
        }
    }

    pub fn message(self) -> ClientMessage {
        ClientMessage::OpenWindowFromProfile {
            profile: self.profile,
            role: self.role,
            cwd: self.cwd,
            name: self.name,
            model: self.model,
            effort: self.effort,
            on_name_taken: self.on_name_taken,
        }
    }
}
