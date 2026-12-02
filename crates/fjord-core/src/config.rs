//! Reading and changing `fjord.json` settings by dot path (`docs/CLI.md`
//! `fjord config`). Pure: callers read and write the file.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;

use serde_json::{Map, Value};

use crate::manifest::{Manifest, ManifestError};

/// Why a config operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// The key is malformed or points through something that is not an
    /// object or list.
    BadKey(String),
    /// The key has no value (unknown, or an optional setting left unset).
    NotSet(String),
    /// The key may not be changed with `fjord config set`.
    Protected {
        /// The key.
        key: String,
        /// What to do instead.
        reason: &'static str,
    },
    /// The new value makes `fjord.json` invalid.
    Invalid(ManifestError),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::BadKey(msg) => f.write_str(msg),
            ConfigError::NotSet(key) => write!(f, "{key} is not set"),
            ConfigError::Protected { key, reason } => {
                write!(f, "{key} cannot be changed with fjord config: {reason}")
            }
            ConfigError::Invalid(e) => write!(f, "{e}"),
        }
    }
}

impl core::error::Error for ConfigError {}

/// Keys `fjord config set` refuses, with what to do instead.
const PROTECTED: &[(&str, &str)] = &[
    ("version", "it is managed by Fjord"),
    ("vault_id", "it identifies the vault and never changes"),
    (
        "paths",
        "zone folders are chosen at `fjord init` and cannot be renamed yet",
    ),
    ("devices", "use the `fjord device` commands (milestone M2)"),
    (
        "encryption.enabled",
        "encryption is turned on with `fjord init --encrypt` (milestone M2)",
    ),
];

/// One step of a key.
enum Segment<'a> {
    Field(&'a str),
    Index(usize),
}

fn parse_key(key: &str) -> Result<Vec<Segment<'_>>, ConfigError> {
    if key.is_empty() {
        return Err(ConfigError::BadKey("the key is empty".into()));
    }
    key.split('.')
        .map(|part| {
            if part.is_empty() {
                Err(ConfigError::BadKey(format!(
                    "`{key}` has an empty part; use dots between names, e.g. git.branch"
                )))
            } else if let Ok(i) = part.parse::<usize>() {
                Ok(Segment::Index(i))
            } else {
                Ok(Segment::Field(part))
            }
        })
        .collect()
}

fn to_value(manifest: &Manifest) -> Value {
    // A manifest is plain data with string keys; this cannot fail.
    serde_json::to_value(manifest).unwrap_or(Value::Null)
}

fn lookup<'v>(mut value: &'v Value, segments: &[Segment<'_>]) -> Option<&'v Value> {
    for segment in segments {
        value = match segment {
            Segment::Field(name) => value.as_object()?.get(*name)?,
            Segment::Index(i) => value.as_array()?.get(*i)?,
        };
    }
    Some(value)
}

/// The effective value at `key`, with defaults filled in.
pub fn get(manifest: &Manifest, key: &str) -> Result<Value, ConfigError> {
    let segments = parse_key(key)?;
    let root = to_value(manifest);
    match lookup(&root, &segments) {
        Some(Value::Null) | None => Err(ConfigError::NotSet(key.to_string())),
        Some(value) => Ok(value.clone()),
    }
}

/// Interpret the text given for a key. When the current value is a string,
/// the text is a string (a JSON string literal is unquoted, and `null`
/// clears it); otherwise it is read as JSON and falls back to a plain
/// string.
pub fn parse_value(current: Option<&Value>, text: &str) -> Value {
    let as_json = serde_json::from_str::<Value>(text);
    match current {
        Some(Value::String(_)) => match as_json {
            Ok(Value::String(s)) => Value::String(s),
            Ok(Value::Null) => Value::Null,
            _ => Value::String(text.to_string()),
        },
        _ => as_json.unwrap_or_else(|_| Value::String(text.to_string())),
    }
}

/// Return a validated copy of `manifest` with `key` set from `text`.
/// Missing objects along the key are created; `null` clears an optional
/// setting.
pub fn set(manifest: &Manifest, key: &str, text: &str) -> Result<Manifest, ConfigError> {
    if let Some((_, reason)) = PROTECTED
        .iter()
        .find(|(p, _)| key == *p || key.starts_with(&format!("{p}.")))
    {
        return Err(ConfigError::Protected {
            key: key.to_string(),
            reason,
        });
    }
    let segments = parse_key(key)?;
    let mut root = to_value(manifest);
    let new_value = parse_value(lookup(&root, &segments), text);

    let mut slot = &mut root;
    for (i, segment) in segments.iter().enumerate() {
        let last = i + 1 == segments.len();
        slot = match segment {
            Segment::Field(name) => {
                if slot.is_null() {
                    *slot = Value::Object(Map::new());
                }
                let Some(object) = slot.as_object_mut() else {
                    return Err(ConfigError::BadKey(format!(
                        "`{key}`: `{name}` is inside a value that has no named settings"
                    )));
                };
                object.entry((*name).to_string()).or_insert(Value::Null)
            }
            Segment::Index(index) => {
                let Some(list) = slot.as_array_mut() else {
                    return Err(ConfigError::BadKey(format!(
                        "`{key}`: item {index} is inside a value that is not a list"
                    )));
                };
                let len = list.len();
                list.get_mut(*index).ok_or_else(|| {
                    ConfigError::BadKey(format!(
                        "`{key}`: there is no item {index} (the list has {len})"
                    ))
                })?
            }
        };
        if last {
            *slot = new_value;
            break;
        }
    }

    let updated: Manifest = serde_json::from_value(root)
        .map_err(|e| ConfigError::Invalid(ManifestError::Parse(e.to_string())))?;
    updated.validate().map_err(ConfigError::Invalid)?;
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest::from_json(
            r#"{"version":1,"vault_id":"01JDX5W6Q8T2Z3N4M5P6R7S8T9",
               "devices":[{"device_id":"k7f3","name":"Mac","preset":"owner"}],
               "backups":[{"name":"usb","provider":"folder","path":"/Volumes/USB"}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn get_fills_in_defaults() {
        let m = manifest();
        assert_eq!(get(&m, "raw.max_file_mb").unwrap(), Value::from(25));
        assert_eq!(get(&m, "git.branch").unwrap(), Value::from("main"));
        assert_eq!(get(&m, "backups.0.name").unwrap(), Value::from("usb"));
        assert!(get(&m, "git").unwrap().is_object());
        assert_eq!(
            get(&m, "curator"),
            Err(ConfigError::NotSet("curator".into()))
        );
        assert_eq!(get(&m, "nope.x"), Err(ConfigError::NotSet("nope.x".into())));
        assert!(matches!(
            get(&m, "git..branch"),
            Err(ConfigError::BadKey(_))
        ));
    }

    #[test]
    fn set_numbers_strings_and_booleans() {
        let m = manifest();
        let m = set(&m, "git.push_idle_seconds", "120").unwrap();
        assert_eq!(m.git.push_idle_seconds, 120);
        // A string setting keeps text as text, even when it looks like JSON.
        let m = set(&m, "git.branch", "true").unwrap();
        assert_eq!(m.git.branch, "true");
        let m = set(&m, "git.remote", "\"upstream\"").unwrap();
        assert_eq!(m.git.remote, "upstream");
        let m = set(&m, "privacy.ner", "false").unwrap();
        assert!(!m.privacy.ner);
        let m = set(&m, "backups.0.schedule_cron", "0 3 * * *").unwrap();
        assert_eq!(m.backups[0].schedule_cron.as_deref(), Some("0 3 * * *"));
        let m = set(&m, "backups.0.schedule_cron", "null").unwrap();
        assert_eq!(m.backups[0].schedule_cron, None);
    }

    #[test]
    fn creates_missing_objects() {
        let m = set(
            &manifest(),
            "embedding",
            r#"{"kind":"local","model":"bge"}"#,
        )
        .unwrap();
        assert_eq!(m.embedding.unwrap().model, "bge");
        let m = set(&manifest(), "curator.device_id", "k7f3").unwrap();
        assert_eq!(m.curator.unwrap().max_changes_per_run, 25);
    }

    #[test]
    fn rejects_invalid_values() {
        let m = manifest();
        for (key, value) in [
            ("raw.max_file_mb", "500"),
            ("raw.max_file_mb", "lots"),
            ("git.push_idle_seconds", "0"),
            ("encryption.capture_default_sensitivity", "high"),
            ("git.typo", "1"),
            ("curator.device_id", "zzzz"),
            ("backups.0.encrypt_archive", "false"),
        ] {
            assert!(
                matches!(set(&m, key, value), Err(ConfigError::Invalid(_))),
                "{key}={value}"
            );
        }
    }

    #[test]
    fn rejects_bad_keys() {
        let m = manifest();
        assert!(matches!(
            set(&m, "backups.3.name", "x"),
            Err(ConfigError::BadKey(_))
        ));
        assert!(matches!(
            set(&m, "raw.max_file_mb.x", "1"),
            Err(ConfigError::BadKey(_))
        ));
        assert!(matches!(set(&m, "", "1"), Err(ConfigError::BadKey(_))));
    }

    #[test]
    fn protected_keys() {
        let m = manifest();
        for key in [
            "version",
            "vault_id",
            "paths",
            "paths.raw",
            "devices.0.name",
            "encryption.enabled",
        ] {
            assert!(
                matches!(set(&m, key, "x"), Err(ConfigError::Protected { .. })),
                "{key}"
            );
        }
        // Not protected: a key that merely starts with the same letters.
        assert!(set(&m, "encryption.hashed_wiki_paths", "true").is_ok());
    }
}
