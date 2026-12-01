//! Raw file sidecars: `<name>.meta.json` beside each raw file (`SPEC.md` §6.4).

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use serde::{Deserialize, Serialize};

use crate::{
    access::Sensitivity,
    id::{is_device_id, is_slug, is_ulid},
    manifest::{ManifestError, Violation},
    note::is_tag,
    time::Timestamp,
};

/// Suffix appended to a raw file's name to get its sidecar's name.
pub const SIDECAR_SUFFIX: &str = ".meta.json";

/// The sidecar path for a raw file path, e.g. `raw/cli/a.pdf` →
/// `raw/cli/a.pdf.meta.json`.
pub fn sidecar_path(raw_path: &str) -> String {
    format!("{raw_path}{SIDECAR_SUFFIX}")
}

/// Whether `path` names a sidecar rather than a raw file.
pub fn is_sidecar(path: &str) -> bool {
    path.ends_with(SIDECAR_SUFFIX)
}

/// Metadata for one captured raw file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSidecar {
    /// Raw file id (ULID); wiki pages list it in `sources`.
    pub id: String,
    /// The client that captured it; also its folder under the raw zone.
    pub client: String,
    /// The device that captured it.
    pub device_id: String,
    /// When it was captured.
    pub captured_at: Timestamp,
    /// The file's name before capture (encrypted when vault encryption is on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    /// Sensitivity label; absent means `private`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitivity: Option<Sensitivity>,
    /// Tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// What there is beside a raw file, where its sidecar belongs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Sidecar {
    /// Nothing: the raw file is unlabelled.
    #[default]
    Absent,
    /// Something that cannot be read as a sidecar. Its label is unknown, so
    /// the raw file counts as `secret`.
    Unreadable,
    /// A readable sidecar.
    Read(RawSidecar),
}

impl Sidecar {
    /// Read the bytes of a sidecar file.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        core::str::from_utf8(bytes)
            .ok()
            .and_then(|text| RawSidecar::from_json(text).ok())
            .map_or(Self::Unreadable, Self::Read)
    }

    /// The metadata, when there is a readable sidecar.
    pub fn metadata(&self) -> Option<&RawSidecar> {
        match self {
            Self::Read(metadata) => Some(metadata),
            Self::Absent | Self::Unreadable => None,
        }
    }

    /// The lowest level the raw file may have because of its sidecar: the
    /// label (`private` when unlabelled), `secret` when the sidecar cannot be
    /// read, and `None` when there is none.
    pub fn sensitivity(&self) -> Option<Sensitivity> {
        match self {
            Self::Absent => None,
            Self::Unreadable => Some(Sensitivity::Secret),
            Self::Read(metadata) => Some(metadata.effective_sensitivity()),
        }
    }
}

impl RawSidecar {
    /// Parse and validate a sidecar.
    pub fn from_json(text: &str) -> Result<Self, ManifestError> {
        let sidecar: RawSidecar =
            serde_json::from_str(text).map_err(|e| ManifestError::Parse(e.to_string()))?;
        sidecar.validate()?;
        Ok(sidecar)
    }

    /// Serialise as pretty-printed JSON with a trailing newline.
    pub fn to_json_pretty(&self) -> String {
        // Plain structs with string keys always serialise.
        let mut out = serde_json::to_string_pretty(self).unwrap_or_default();
        out.push('\n');
        out
    }

    /// The sensitivity to enforce: the label, or `private` when unlabelled.
    pub fn effective_sensitivity(&self) -> Sensitivity {
        self.sensitivity.unwrap_or_default()
    }

    /// Check every rule the types do not already enforce.
    pub fn validate(&self) -> Result<(), ManifestError> {
        let mut violations = Vec::new();
        let mut fail = |field: &str, message: &str| {
            violations.push(Violation {
                field: field.to_string(),
                message: message.to_string(),
            });
        };
        if !is_ulid(&self.id) {
            fail("id", "must be a ULID");
        }
        if !is_slug(&self.client) {
            fail(
                "client",
                "must be 1 to 32 lowercase letters, digits, - or _",
            );
        }
        if !is_device_id(&self.device_id) {
            fail("device_id", "must be 4 to 16 lowercase letters or digits");
        }
        if self
            .original_name
            .as_deref()
            .is_some_and(|n| n.trim().is_empty())
        {
            fail("original_name", "must not be empty");
        }
        for (i, tag) in self.tags.iter().enumerate() {
            if !is_tag(tag) {
                fail(
                    &format!("tags[{i}]"),
                    "must be non-empty, without spaces or a leading #",
                );
            }
        }
        if violations.is_empty() {
            Ok(())
        } else {
            Err(ManifestError::Invalid(violations))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn sample() -> RawSidecar {
        RawSidecar {
            id: "01JDX5Z0000000000000000000".into(),
            client: "cli".into(),
            device_id: "k7f3ab".into(),
            captured_at: Timestamp::parse("2026-11-30T19:00:00Z").unwrap(),
            original_name: Some("Scan 12.pdf".into()),
            sensitivity: Some(Sensitivity::Internal),
            tags: vec!["receipts".into()],
        }
    }

    #[test]
    fn round_trips() {
        let s = sample();
        assert_eq!(RawSidecar::from_json(&s.to_json_pretty()).unwrap(), s);
    }

    #[test]
    fn minimal_sidecar_defaults_to_private() {
        let s = RawSidecar::from_json(
            r#"{"id":"01JDX5Z0000000000000000000","client":"phone","device_id":"p9x2","captured_at":"2026-11-30T19:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(s.effective_sensitivity(), Sensitivity::Private);
        assert!(s.tags.is_empty());
    }

    #[test]
    fn only_a_readable_sidecar_can_lower_the_level_from_secret() {
        let json = sample().to_json_pretty();
        let read = Sidecar::from_bytes(json.as_bytes());
        assert_eq!(read, Sidecar::Read(sample()));
        assert_eq!(read.sensitivity(), Some(Sensitivity::Internal));
        assert_eq!(Sidecar::Absent.sensitivity(), None);
        let field = json.replacen('{', "{\"Sensitivity\": \"secret\",", 1);
        let level = json.replace("internal", "secrt");
        let marked = format!("\u{feff}{json}");
        for bytes in [
            &b""[..],
            b"{}",
            b"\xff\xfe",
            &json.as_bytes()[..json.len() / 2],
            field.as_bytes(),
            level.as_bytes(),
            marked.as_bytes(),
        ] {
            let sidecar = Sidecar::from_bytes(bytes);
            assert_eq!(sidecar, Sidecar::Unreadable);
            assert_eq!(sidecar.sensitivity(), Some(Sensitivity::Secret));
            assert_eq!(sidecar.metadata(), None);
        }
    }

    #[test]
    fn rejects_bad_fields() {
        let mut s = sample();
        s.id = "x".into();
        s.client = "CLI".into();
        s.tags = vec!["two words".into()];
        let Err(ManifestError::Invalid(v)) = RawSidecar::from_json(&s.to_json_pretty()) else {
            panic!("expected violations");
        };
        let fields: Vec<&str> = v.iter().map(|v| v.field.as_str()).collect();
        assert_eq!(fields, ["id", "client", "tags[0]"]);
    }

    #[test]
    fn rejects_unknown_fields_and_bad_timestamps() {
        let bad_field = r#"{"id":"01JDX5Z0000000000000000000","client":"cli","device_id":"k7f3","captured_at":"2026-11-30T19:00:00Z","extra":1}"#;
        assert!(matches!(
            RawSidecar::from_json(bad_field),
            Err(ManifestError::Parse(_))
        ));
        let bad_time = r#"{"id":"01JDX5Z0000000000000000000","client":"cli","device_id":"k7f3","captured_at":"yesterday"}"#;
        assert!(matches!(
            RawSidecar::from_json(bad_time),
            Err(ManifestError::Parse(_))
        ));
    }

    #[test]
    fn paths() {
        assert_eq!(sidecar_path("raw/cli/a.pdf"), "raw/cli/a.pdf.meta.json");
        assert!(is_sidecar("raw/cli/a.pdf.meta.json"));
        assert!(!is_sidecar("raw/cli/a.pdf"));
    }
}
