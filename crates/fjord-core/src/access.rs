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

/// An MCP tool (`SPEC.md` §13.1). The name is `fjord_` plus the tool's
/// short name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    /// `fjord_search`
    Search,
    /// `fjord_list`
    List,
    /// `fjord_read`
    Read,
    /// `fjord_graph`
    Graph,
    /// `fjord_changes`
    Changes,
    /// `fjord_capture`
    Capture,
    /// `fjord_wiki_write`
    WikiWrite,
    /// `fjord_wiki_move`
    WikiMove,
    /// `fjord_wiki_delete`
    WikiDelete,
    /// `fjord_out_write`
    OutWrite,
    /// `fjord_pending`
    Pending,
    /// `fjord_mark_digested`
    MarkDigested,
    /// `fjord_status`
    Status,
}

impl Tool {
    /// Every tool.
    pub const ALL: [Tool; 13] = [
        Tool::Search,
        Tool::List,
        Tool::Read,
        Tool::Graph,
        Tool::Changes,
        Tool::Capture,
        Tool::WikiWrite,
        Tool::WikiMove,
        Tool::WikiDelete,
        Tool::OutWrite,
        Tool::Pending,
        Tool::MarkDigested,
        Tool::Status,
    ];

    /// The MCP tool name, e.g. `fjord_search`.
    pub const fn name(self) -> &'static str {
        match self {
            Tool::Search => "fjord_search",
            Tool::List => "fjord_list",
            Tool::Read => "fjord_read",
            Tool::Graph => "fjord_graph",
            Tool::Changes => "fjord_changes",
            Tool::Capture => "fjord_capture",
            Tool::WikiWrite => "fjord_wiki_write",
            Tool::WikiMove => "fjord_wiki_move",
            Tool::WikiDelete => "fjord_wiki_delete",
            Tool::OutWrite => "fjord_out_write",
            Tool::Pending => "fjord_pending",
            Tool::MarkDigested => "fjord_mark_digested",
            Tool::Status => "fjord_status",
        }
    }

    /// The tool with this MCP name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
}

impl Preset {
    /// Whether a client with this preset may call `tool` (`SPEC.md` §13.2).
    /// `fjord_status` is allowed for every preset, with output limited by
    /// scope for all but `owner` and `curator`.
    pub const fn may_call(self, tool: Tool) -> bool {
        use Preset as P;
        use Tool as T;
        match tool {
            T::Search | T::List | T::Read | T::Graph | T::Changes => {
                matches!(self, P::Owner | P::Curator | P::Assistant | P::Reader)
            }
            T::Capture => matches!(self, P::Owner | P::Capture | P::Assistant),
            T::WikiWrite | T::WikiMove | T::WikiDelete => matches!(self, P::Owner | P::Curator),
            T::OutWrite => matches!(self, P::Owner | P::Assistant),
            T::Pending | T::MarkDigested => matches!(self, P::Owner | P::Curator),
            T::Status => true,
        }
    }

    /// Whether `fjord_status` shows this preset everything (`owner`,
    /// `curator`) rather than a limited view.
    pub const fn full_status(self) -> bool {
        matches!(self, Preset::Owner | Preset::Curator)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_matches_spec() {
        // Rows of SPEC.md §13.2: owner, curator, capture, assistant, reader.
        let rows: [(&[Tool], [bool; 5]); 6] = [
            (
                &[
                    Tool::Search,
                    Tool::List,
                    Tool::Read,
                    Tool::Graph,
                    Tool::Changes,
                ],
                [true, true, false, true, true],
            ),
            (&[Tool::Capture], [true, false, true, true, false]),
            (
                &[Tool::WikiWrite, Tool::WikiMove, Tool::WikiDelete],
                [true, true, false, false, false],
            ),
            (&[Tool::OutWrite], [true, false, false, true, false]),
            (
                &[Tool::Pending, Tool::MarkDigested],
                [true, true, false, false, false],
            ),
            (&[Tool::Status], [true, true, true, true, true]),
        ];
        let presets = [
            Preset::Owner,
            Preset::Curator,
            Preset::Capture,
            Preset::Assistant,
            Preset::Reader,
        ];
        let mut covered = 0;
        for (tools, allowed) in rows {
            for tool in tools {
                covered += 1;
                for (preset, expect) in presets.iter().zip(allowed) {
                    assert_eq!(preset.may_call(*tool), expect, "{preset:?} {tool:?}");
                }
            }
        }
        assert_eq!(covered, Tool::ALL.len(), "every tool has a row");
        assert!(Preset::Owner.full_status() && !Preset::Reader.full_status());
    }

    #[test]
    fn names_round_trip() {
        for tool in Tool::ALL {
            assert_eq!(Tool::from_name(tool.name()), Some(tool));
        }
        assert_eq!(Tool::from_name("fjord_nope"), None);
    }
}
