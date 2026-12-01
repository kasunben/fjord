//! Reading a raw file's sidecar from the working tree (`SPEC.md` §6.4).

use std::{fs, io::ErrorKind, path::Path};

use fjord_core::sidecar::{Sidecar, sidecar_path};

/// What lies where the sidecar of `raw_path` belongs. Anything there that
/// cannot be read as a sidecar, a symlink or a folder included, is
/// [`Sidecar::Unreadable`].
///
/// The caller must already know that `raw_path` is reached without following
/// a symlink: the sidecar sits in the same folder.
pub fn read_sidecar(root: &Path, raw_path: &str) -> Sidecar {
    let path = root.join(sidecar_path(raw_path));
    match fs::symlink_metadata(&path) {
        // A name too long for the file system cannot have a sidecar.
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::InvalidFilename) => {
            Sidecar::Absent
        }
        Ok(found) if found.is_file() => {
            fs::read(&path).map_or(Sidecar::Unreadable, |bytes| Sidecar::from_bytes(&bytes))
        }
        _ => Sidecar::Unreadable,
    }
}
