//! Sensitivity levels and access presets (`SPEC.md` §8.1, §8.2).

use serde::{Deserialize, Serialize};

/// How sensitive a note is. Ordered from least to most sensitive.
/// Unlabelled notes are treated as [`Sensitivity::Private`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    /// Safe to share with anyone.
    Public,
    /// Fine for trusted assistants and readers.
    Internal,
    /// Personal; the default for unlabelled notes.
    #[default]
    Private,
    /// Never indexed on disk, never sent to cloud models.
    Secret,
}

impl Sensitivity {
    /// All levels, least sensitive first.
    pub const ALL: [Sensitivity; 4] = [
        Sensitivity::Public,
        Sensitivity::Internal,
        Sensitivity::Private,
        Sensitivity::Secret,
    ];

    /// The level's name as written in files and on the command line.
    pub const fn as_str(self) -> &'static str {
        match self {
            Sensitivity::Public => "public",
            Sensitivity::Internal => "internal",
            Sensitivity::Private => "private",
            Sensitivity::Secret => "secret",
        }
    }

    /// Parse a level name such as `private`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == name)
    }
}

impl core::fmt::Display for Sensitivity {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The access level granted to a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    /// Full access ("Full access").
    Owner,
    /// Reads raw and wiki, writes wiki through a review branch.
    Curator,
    /// Writes only to its own raw folder ("Add notes only").
    Capture,
    /// Reads wiki and out, writes out ("Everyday notes").
    Assistant,
    /// Reads the wiki only ("Read only").
    Reader,
}
