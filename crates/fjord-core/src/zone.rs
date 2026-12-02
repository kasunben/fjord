//! Logical vault zones (`SPEC.md` §6.2).

use serde::{Deserialize, Serialize};

/// A logical area of the vault. Each zone maps to a folder named in
/// `fjord.json` `paths`; the zone name itself never changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Zone {
    /// Captured sources of any file type. Write-once.
    Raw,
    /// Curated Markdown pages.
    Wiki,
    /// Deliverables in any format.
    Out,
}

impl Zone {
    /// All zones, in canonical order.
    pub const ALL: [Zone; 3] = [Zone::Raw, Zone::Wiki, Zone::Out];

    /// The logical zone name, which is also its default folder name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Zone::Raw => "raw",
            Zone::Wiki => "wiki",
            Zone::Out => "out",
        }
    }
}

impl core::fmt::Display for Zone {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}
