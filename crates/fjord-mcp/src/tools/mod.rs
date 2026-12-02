//! The tools themselves, as plain functions over a [`Context`], so the CLI
//! can run the same code as the MCP server.
//!
//! Every function checks the preset first (`AGENTS.md` invariant 3).

mod capture;
mod list;
mod read;
mod search;
mod status;
mod wiki_write;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use fjord_core::{
    access::{Preset, Tool},
    note::is_tag,
    zone::Zone,
};
use fjord_git::{Git, Vault, VaultError, VaultLock};
use fjord_index::Index;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, ToolError};

pub use capture::{CaptureArgs, Captured, SensitivityName, capture};
pub use list::{ListArgs, ListItem, list};
pub use read::{MAX_READ_BYTES, Note, ReadArgs, Source, read, read_whole};
pub use search::{SearchArgs, SearchHit, search};
pub use status::{StatusArgs, status};
pub use wiki_write::{PageWritten, WikiWriteArgs, wiki_write};

/// Longest title sent in a list or search result.
const MAX_TITLE_CHARS: usize = 200;

/// What tool calls act on: one vault, for one client preset.
#[derive(Debug, Clone)]
pub struct Context {
    root: PathBuf,
    preset: Preset,
    git: Git,
    lock_wait: Duration,
}

impl Context {
    /// A context for the vault at `root`. The preset must come from the
    /// transport or authentication, never from a client's own claim.
    pub fn new(root: PathBuf, preset: Preset) -> Self {
        Self {
            git: Git::at(&root),
            lock_wait: fjord_git::wait_from_env(),
            root,
            preset,
        }
    }

    /// Run Git through `git`, which must work on the same vault.
    pub fn with_git(mut self, git: Git) -> Self {
        self.git = git;
        self
    }

    /// Wait this long for another writer before giving up.
    pub fn with_lock_wait(mut self, wait: Duration) -> Self {
        self.lock_wait = wait;
        self
    }

    /// The preset these tool calls act for.
    pub fn preset(&self) -> Preset {
        self.preset
    }

    /// The same vault and settings, for another preset. Only for a transport
    /// that has authenticated the client.
    pub(crate) fn with_preset(mut self, preset: Preset) -> Self {
        self.preset = preset;
        self
    }

    /// How long each wait for another writer may take.
    pub(crate) fn lock_wait(&self) -> Duration {
        self.lock_wait
    }

    /// The vault's root folder.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// The vault, for a transport setting itself up.
    pub(crate) fn vault_for_server(&self) -> Result<Vault, VaultError> {
        Vault::open_root(self.root.clone())
    }

    /// Refuse a tool the preset may not call. "Not allowed" is reported as
    /// `not_found`, like a tool that does not exist (`SPEC.md` §8.3).
    pub fn guard(&self, tool: Tool) -> Result<(), ToolError> {
        // MVP limit (SPEC.md §13.4): until redaction (M3) and the curator's
        // review branch (M4) exist, only the owner may read notes or write
        // the wiki. Capture and status reveal no note content.
        let supported =
            matches!(tool, Tool::Capture | Tool::Status) || self.preset == Preset::Owner;
        if supported && self.preset.may_call(tool) {
            Ok(())
        } else {
            Err(ToolError::not_found(tool.name()))
        }
    }

    fn vault(&self) -> Result<Vault, ToolError> {
        Ok(Vault::open_root(self.root.clone())?)
    }

    /// The index, brought up to date with the working tree. The vault lock
    /// is held while syncing, so half-written captures are never indexed.
    fn synced_index(&self, vault: &Vault) -> Result<Index, ToolError> {
        let rules = vault.ignore_rules()?;
        let _lock = VaultLock::acquire(&vault.root, self.lock_wait)?;
        let mut index = Index::open(&vault.root)?.with_git(self.git.clone());
        index.sync(&vault.manifest, &rules)?;
        Ok(index)
    }
}

/// A zone, by its logical name whatever its folder is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ZoneName {
    /// Captured sources.
    Raw,
    /// Curated Markdown pages.
    Wiki,
    /// Deliverables.
    Out,
}

impl From<ZoneName> for Zone {
    fn from(name: ZoneName) -> Self {
        match name {
            ZoneName::Raw => Zone::Raw,
            ZoneName::Wiki => Zone::Wiki,
            ZoneName::Out => Zone::Out,
        }
    }
}

/// An `invalid_argument` error.
fn invalid(message: impl Into<String>) -> ToolError {
    ToolError::new(ErrorCode::InvalidArgument, message)
}

fn check_tags(tags: &[String]) -> Result<(), ToolError> {
    match tags.iter().find(|t| !is_tag(t)) {
        Some(bad) => Err(invalid(format!(
            "tag `{bad}` must be non-empty, without spaces or a leading #"
        ))),
        None => Ok(()),
    }
}

/// At most `max` characters of `text`.
fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}
