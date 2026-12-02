//! The `fjord.json` vault manifest (`SPEC.md` §6.3).
//!
//! [`Manifest::from_json`] parses and validates a manifest. Parsing is
//! strict: unknown fields are rejected so typos never pass silently.
//! The JSON Schema in `schemas/fjord-v1.json` mirrors these rules.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;

use serde::{Deserialize, Serialize};

use crate::{
    access::{Preset, Sensitivity},
    id::{is_device_id, is_slug, is_ulid},
    zone::Zone,
};

/// File name of the manifest at the vault root.
pub const MANIFEST_FILE: &str = "fjord.json";

/// The manifest format version this crate reads and writes.
pub const MANIFEST_VERSION: u32 = 1;

/// Published URL of the JSON Schema for this manifest version.
pub const SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/kasunben/fjord/v0.1.0/schemas/fjord-v1.json";

/// Top-level folder names a zone may not use.
pub const RESERVED_DIRS: &[&str] = &["keys"];

/// Largest allowed `raw.max_file_mb` (GitHub rejects files over 100 MB).
pub const MAX_RAW_FILE_MB: u32 = 100;

/// Largest allowed `git.push_idle_seconds` (one day).
pub const MAX_PUSH_IDLE_SECONDS: u32 = 86_400;

/// A parsed `fjord.json` manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// JSON Schema URL, for editor support.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Manifest format version; must equal [`MANIFEST_VERSION`].
    pub version: u32,
    /// Vault identifier (ULID).
    pub vault_id: String,
    /// Folder name for each zone.
    #[serde(default)]
    pub paths: Paths,
    /// Devices known to the vault.
    #[serde(default)]
    pub devices: Vec<Device>,
    /// Encryption settings.
    #[serde(default)]
    pub encryption: Encryption,
    /// Raw zone settings.
    #[serde(default)]
    pub raw: RawSettings,
    /// Curator settings, if a curator is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curator: Option<Curator>,
    /// Embedding settings, if semantic search is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding: Option<Embedding>,
    /// Privacy detection settings.
    #[serde(default)]
    pub privacy: Privacy,
    /// Git sync settings.
    #[serde(default)]
    pub git: GitSettings,
    /// Backup targets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backups: Vec<Backup>,
}

/// Folder name for each zone (`SPEC.md` §6.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Paths {
    /// Raw zone folder (default `raw`).
    pub raw: String,
    /// Wiki zone folder (default `wiki`).
    pub wiki: String,
    /// Out zone folder (default `out`).
    pub out: String,
}

impl Default for Paths {
    fn default() -> Self {
        Self {
            raw: Zone::Raw.as_str().to_string(),
            wiki: Zone::Wiki.as_str().to_string(),
            out: Zone::Out.as_str().to_string(),
        }
    }
}

impl Paths {
    /// The folder name configured for `zone`.
    pub fn dir(&self, zone: Zone) -> &str {
        match zone {
            Zone::Raw => &self.raw,
            Zone::Wiki => &self.wiki,
            Zone::Out => &self.out,
        }
    }

    /// The zone whose folder is `dir`, if any.
    pub fn zone_of(&self, dir: &str) -> Option<Zone> {
        Zone::ALL.into_iter().find(|z| self.dir(*z) == dir)
    }
}

/// A device listed in the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// Short random device id.
    pub device_id: String,
    /// Human-readable name, e.g. "MacBook Pro".
    pub name: String,
    /// Access preset granted to the device.
    pub preset: Preset,
}

/// Encryption settings (`SPEC.md` §7).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Encryption {
    /// Whether vault content is encrypted in Git.
    pub enabled: bool,
    /// Store wiki files under hashed names with an encrypted path map.
    pub hashed_wiki_paths: bool,
    /// Level raw captures are encrypted to when the client picks none.
    pub capture_default_sensitivity: Sensitivity,
}

/// Raw zone settings (`SPEC.md` §6.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RawSettings {
    /// Maximum size of a captured file, in megabytes.
    pub max_file_mb: u32,
}

impl Default for RawSettings {
    fn default() -> Self {
        Self { max_file_mb: 25 }
    }
}

/// Curator settings (`SPEC.md` §11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curator {
    /// The one device that runs digests.
    pub device_id: String,
    /// Model providers.
    #[serde(default)]
    pub providers: Vec<CuratorProvider>,
    /// Raw clients whose curator runs may auto-merge.
    #[serde(default)]
    pub auto_merge_sources: Vec<String>,
    /// Maximum pages a run may change or delete.
    #[serde(default = "default_max_changes_per_run")]
    pub max_changes_per_run: u32,
}

fn default_max_changes_per_run() -> u32 {
    25
}

/// A curator model provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CuratorProvider {
    /// Provider name, unique within the manifest.
    pub name: String,
    /// API flavour.
    pub kind: ProviderKind,
    /// API base URL; required for `openai-compatible`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Model identifier.
    pub model: String,
    /// Most sensitive level this provider may receive.
    pub max_sensitivity: Sensitivity,
    /// Whether the provider is used.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// API flavour of a curator provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    /// OpenAI-compatible chat API (Ollama, llama.cpp, LM Studio, most clouds).
    OpenaiCompatible,
    /// Anthropic Messages API.
    Anthropic,
}

/// Embedding settings (`SPEC.md` §9.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Embedding {
    /// Where embeddings are computed.
    pub kind: EmbeddingKind,
    /// Model identifier.
    pub model: String,
}

/// Where embeddings are computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EmbeddingKind {
    /// A local model.
    Local,
}

/// Privacy detection settings (`SPEC.md` §8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Privacy {
    /// Pattern detectors for secrets and personal data.
    pub detectors: bool,
    /// Local entity recognition for names and places.
    pub ner: bool,
}

impl Default for Privacy {
    fn default() -> Self {
        Self {
            detectors: true,
            ner: true,
        }
    }
}

/// Git sync settings (`SPEC.md` §10.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitSettings {
    /// Remote name.
    pub remote: String,
    /// Branch name.
    pub branch: String,
    /// Seconds without activity before pushing.
    pub push_idle_seconds: u32,
}

impl Default for GitSettings {
    fn default() -> Self {
        Self {
            remote: "origin".to_string(),
            branch: "main".to_string(),
            push_idle_seconds: 60,
        }
    }
}

/// A backup target (`SPEC.md` §14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    /// Target name, unique within the manifest.
    pub name: String,
    /// Provider type.
    pub provider: BackupProvider,
    /// Destination folder; required for `folder`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// rclone remote, e.g. `gdrive:FjordBackups`; required for `rclone`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// Encrypt the archive before upload.
    #[serde(default = "default_true")]
    pub encrypt_archive: bool,
    /// Five-field cron schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_cron: Option<String>,
}

/// Backup provider type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupProvider {
    /// Copy into a local or synced folder.
    Folder,
    /// Upload with rclone.
    Rclone,
}

fn default_true() -> bool {
    true
}

/// One failed validation rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// Dotted path of the offending field, e.g. `paths.raw`.
    pub field: String,
    /// What is wrong, in plain words.
    pub message: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

/// Why a manifest could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// The text is not valid JSON or does not match the manifest shape.
    Parse(String),
    /// The manifest parsed but breaks one or more rules.
    Invalid(Vec<Violation>),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Parse(msg) => write!(f, "fjord.json could not be read: {msg}"),
            ManifestError::Invalid(violations) => {
                f.write_str("fjord.json is invalid:")?;
                for v in violations {
                    write!(f, "\n  - {v}")?;
                }
                Ok(())
            }
        }
    }
}

impl core::error::Error for ManifestError {}

impl Manifest {
    /// A new manifest with default settings for the given vault id.
    pub fn new(vault_id: impl Into<String>) -> Self {
        Self {
            schema: Some(SCHEMA_URL.to_string()),
            version: MANIFEST_VERSION,
            vault_id: vault_id.into(),
            paths: Paths::default(),
            devices: Vec::new(),
            encryption: Encryption::default(),
            raw: RawSettings::default(),
            curator: None,
            embedding: None,
            privacy: Privacy::default(),
            git: GitSettings::default(),
            backups: Vec::new(),
        }
    }

    /// Parse and validate a manifest.
    pub fn from_json(text: &str) -> Result<Self, ManifestError> {
        let manifest: Manifest =
            serde_json::from_str(text).map_err(|e| ManifestError::Parse(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Serialise as pretty-printed JSON with a trailing newline.
    pub fn to_json_pretty(&self) -> String {
        // Serialising plain structs with string keys cannot fail.
        let mut out = serde_json::to_string_pretty(self).unwrap_or_default();
        out.push('\n');
        out
    }

    /// Check every rule that the type system does not already enforce.
    pub fn validate(&self) -> Result<(), ManifestError> {
        let mut v = Validator::default();

        if self.version != MANIFEST_VERSION {
            v.fail(
                "version",
                format!("must be {MANIFEST_VERSION}, found {}", self.version),
            );
        }
        if !is_ulid(&self.vault_id) {
            v.fail(
                "vault_id",
                "must be a ULID (26 Crockford base32 characters)",
            );
        }

        self.validate_paths(&mut v);
        self.validate_devices(&mut v);

        if !(1..=MAX_RAW_FILE_MB).contains(&self.raw.max_file_mb) {
            v.fail(
                "raw.max_file_mb",
                format!("must be between 1 and {MAX_RAW_FILE_MB}"),
            );
        }

        if let Some(curator) = &self.curator {
            self.validate_curator(curator, &mut v);
        }
        if let Some(embedding) = &self.embedding
            && embedding.model.trim().is_empty()
        {
            v.fail("embedding.model", "must not be empty");
        }

        if self.git.remote.trim().is_empty() {
            v.fail("git.remote", "must not be empty");
        }
        if self.git.branch.trim().is_empty() {
            v.fail("git.branch", "must not be empty");
        }
        if !(1..=MAX_PUSH_IDLE_SECONDS).contains(&self.git.push_idle_seconds) {
            v.fail(
                "git.push_idle_seconds",
                format!("must be between 1 and {MAX_PUSH_IDLE_SECONDS}"),
            );
        }

        self.validate_backups(&mut v);

        v.finish()
    }

    fn validate_paths(&self, v: &mut Validator) {
        for zone in Zone::ALL {
            let dir = self.paths.dir(zone);
            let field = format!("paths.{zone}");
            if let Err(msg) = check_dir_name(dir) {
                v.fail(&field, msg);
            }
        }
        for (i, a) in Zone::ALL.iter().enumerate() {
            for b in &Zone::ALL[i + 1..] {
                if self.paths.dir(*a).eq_ignore_ascii_case(self.paths.dir(*b)) {
                    v.fail(
                        &format!("paths.{b}"),
                        format!(
                            "must differ from paths.{a} (names are compared case-insensitively)"
                        ),
                    );
                }
            }
        }
    }

    fn validate_devices(&self, v: &mut Validator) {
        for (i, device) in self.devices.iter().enumerate() {
            if !is_device_id(&device.device_id) {
                v.fail(
                    &format!("devices[{i}].device_id"),
                    "must be 4 to 16 lowercase letters or digits",
                );
            }
            if self.devices[..i]
                .iter()
                .any(|d| d.device_id == device.device_id)
            {
                v.fail(&format!("devices[{i}].device_id"), "is listed twice");
            }
            if device.name.trim().is_empty() || device.name.chars().count() > 64 {
                v.fail(&format!("devices[{i}].name"), "must be 1 to 64 characters");
            }
        }
    }

    fn validate_curator(&self, curator: &Curator, v: &mut Validator) {
        if !self
            .devices
            .iter()
            .any(|d| d.device_id == curator.device_id)
        {
            v.fail("curator.device_id", "must name a device listed in devices");
        }
        for (i, p) in curator.providers.iter().enumerate() {
            let at = |f: &str| format!("curator.providers[{i}].{f}");
            if !is_slug(&p.name) {
                v.fail(
                    &at("name"),
                    "must be 1 to 32 lowercase letters, digits, - or _",
                );
            }
            if curator.providers[..i].iter().any(|q| q.name == p.name) {
                v.fail(&at("name"), "is listed twice");
            }
            if p.model.trim().is_empty() {
                v.fail(&at("model"), "must not be empty");
            }
            match (&p.base_url, p.kind) {
                (None, ProviderKind::OpenaiCompatible) => {
                    v.fail(
                        &at("base_url"),
                        "is required for openai-compatible providers",
                    );
                }
                (Some(url), _) if !is_http_url(url) => {
                    v.fail(&at("base_url"), "must start with http:// or https://");
                }
                _ => {}
            }
        }
        for (i, source) in curator.auto_merge_sources.iter().enumerate() {
            if !is_slug(source) {
                v.fail(
                    &format!("curator.auto_merge_sources[{i}]"),
                    "must be a client name (lowercase letters, digits, - or _)",
                );
            }
        }
        if curator.max_changes_per_run == 0 {
            v.fail("curator.max_changes_per_run", "must be at least 1");
        }
    }

    fn validate_backups(&self, v: &mut Validator) {
        for (i, b) in self.backups.iter().enumerate() {
            let at = |f: &str| format!("backups[{i}].{f}");
            if !is_slug(&b.name) {
                v.fail(
                    &at("name"),
                    "must be 1 to 32 lowercase letters, digits, - or _",
                );
            }
            if self.backups[..i].iter().any(|c| c.name == b.name) {
                v.fail(&at("name"), "is listed twice");
            }
            match b.provider {
                BackupProvider::Folder => {
                    if b.path.as_deref().is_none_or(|p| p.trim().is_empty()) {
                        v.fail(&at("path"), "is required for folder backups");
                    }
                    if b.remote.is_some() {
                        v.fail(&at("remote"), "is only allowed for rclone backups");
                    }
                }
                BackupProvider::Rclone => {
                    if b.remote.as_deref().is_none_or(|r| !r.contains(':')) {
                        v.fail(
                            &at("remote"),
                            "is required for rclone backups, e.g. gdrive:Fjord",
                        );
                    }
                    if b.path.is_some() {
                        v.fail(&at("path"), "is only allowed for folder backups");
                    }
                }
            }
            if !b.encrypt_archive && !self.encryption.enabled {
                v.fail(
                    &at("encrypt_archive"),
                    "must be true while vault encryption is off",
                );
            }
            if let Some(cron) = &b.schedule_cron
                && cron.split_whitespace().count() != 5
            {
                v.fail(&at("schedule_cron"), "must have five cron fields");
            }
        }
    }
}

/// Check a zone folder name: a single path segment of 1 to 64 ASCII
/// letters, digits, `.`, `-` or `_`, not starting with `.` and not
/// reserved.
fn check_dir_name(dir: &str) -> Result<(), &'static str> {
    if dir.is_empty() || dir.len() > 64 {
        return Err("must be 1 to 64 characters");
    }
    if dir.starts_with('.') {
        return Err("must not start with '.'");
    }
    if !dir
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err("must be a single folder name using letters, digits, '.', '-' or '_'");
    }
    if RESERVED_DIRS.iter().any(|r| r.eq_ignore_ascii_case(dir)) {
        return Err("is reserved by Fjord");
    }
    Ok(())
}

fn is_http_url(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty())
}

#[derive(Default)]
struct Validator {
    violations: Vec<Violation>,
}

impl Validator {
    fn fail(&mut self, field: &str, message: impl Into<String>) {
        self.violations.push(Violation {
            field: field.to_string(),
            message: message.into(),
        });
    }

    fn finish(self) -> Result<(), ManifestError> {
        if self.violations.is_empty() {
            Ok(())
        } else {
            Err(ManifestError::Invalid(self.violations))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01JDX5W6Q8T2Z3N4M5P6R7S8T9";

    #[test]
    fn new_manifest_is_valid_and_round_trips() {
        let m = Manifest::new(ID);
        m.validate().unwrap();
        let parsed = Manifest::from_json(&m.to_json_pretty()).unwrap();
        assert_eq!(parsed, m);
    }

    #[test]
    fn minimal_manifest_uses_defaults() {
        let m = Manifest::from_json(&format!(r#"{{"version":1,"vault_id":"{ID}"}}"#)).unwrap();
        assert_eq!(m.paths.dir(Zone::Raw), "raw");
        assert_eq!(m.paths.dir(Zone::Wiki), "wiki");
        assert_eq!(m.paths.dir(Zone::Out), "out");
        assert_eq!(m.raw.max_file_mb, 25);
        assert_eq!(m.git.push_idle_seconds, 60);
        assert_eq!(
            m.encryption.capture_default_sensitivity,
            Sensitivity::Private
        );
    }

    #[test]
    fn custom_zone_folders() {
        let m = Manifest::from_json(&format!(
            r#"{{"version":1,"vault_id":"{ID}","paths":{{"raw":"stdin","out":"stdout"}}}}"#
        ))
        .unwrap();
        assert_eq!(m.paths.dir(Zone::Raw), "stdin");
        assert_eq!(m.paths.dir(Zone::Wiki), "wiki");
        assert_eq!(m.paths.zone_of("stdout"), Some(Zone::Out));
        assert_eq!(m.paths.zone_of("raw"), None);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let err = Manifest::from_json(&format!(
            r#"{{"version":1,"vault_id":"{ID}","pathz":{{}}}}"#
        ))
        .unwrap_err();
        assert!(matches!(err, ManifestError::Parse(_)));
    }

    #[test]
    fn collects_every_violation() {
        let err = Manifest::from_json(
            r#"{"version":2,"vault_id":"nope","paths":{"raw":"a","wiki":"A"}}"#,
        )
        .unwrap_err();
        let ManifestError::Invalid(v) = err else {
            panic!("expected violations");
        };
        let fields: Vec<&str> = v.iter().map(|v| v.field.as_str()).collect();
        assert_eq!(fields, ["version", "vault_id", "paths.wiki"]);
    }
}
