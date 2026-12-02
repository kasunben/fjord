//! Static tokens for the HTTP transport (`SPEC.md` §8.5).
//!
//! Only a token's SHA-256 is stored, in `.fjord/tokens.json`, readable by
//! the owner of the machine alone. The token itself is held just long enough
//! to be shown once. The MVP has one token, `owner`; named tokens with
//! other presets arrive with milestone M5.

use std::{
    fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use fjord_core::{access::Preset, time::Timestamp};
use fjord_git::{LockError, VaultLock, ids};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// The token file's path relative to the vault root.
pub const TOKENS_FILE: &str = ".fjord/tokens.json";

/// What every token starts with, so a leaked one can be recognised.
pub const TOKEN_PREFIX: &str = "fjord_";

/// Random bytes in a token.
const TOKEN_BYTES: usize = 32;

/// The name of the MVP's only token.
const OWNER: &str = "owner";

/// Version of the token file's layout.
const VERSION: u32 = 1;

/// The token file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenFile {
    version: u32,
    tokens: Vec<Entry>,
}

/// One stored token.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    preset: Preset,
    /// SHA-256 of the token, in hex.
    sha256: String,
    created: Timestamp,
}

/// Why the token file could not be used.
#[derive(Debug)]
pub enum TokenError {
    /// It could not be read or written.
    Io(io::Error),
    /// The vault lock could not be taken.
    Lock(LockError),
    /// Its contents are not a token file this version understands.
    Invalid(String),
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenError::Io(e) => write!(f, "cannot read or write {TOKENS_FILE}: {e}"),
            TokenError::Lock(e) => write!(f, "{e}"),
            TokenError::Invalid(why) => write!(
                f,
                "{TOKENS_FILE} cannot be used: {why}. Delete it and run \
                 `fjord serve --http` in a terminal to make a new token."
            ),
        }
    }
}

impl std::error::Error for TokenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            TokenError::Io(e) => Some(e),
            TokenError::Lock(e) => Some(e),
            TokenError::Invalid(_) => None,
        }
    }
}

impl From<io::Error> for TokenError {
    fn from(e: io::Error) -> Self {
        TokenError::Io(e)
    }
}

/// The tokens one vault accepts.
#[derive(Debug, Clone)]
pub struct Tokens {
    root: PathBuf,
}

impl Tokens {
    /// The tokens of the vault at `root`.
    pub fn of(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Whether the vault has a token. A file that cannot be used is an error.
    pub fn exist(&self) -> Result<bool, TokenError> {
        Ok(self.load()?.is_some())
    }

    /// The preset `presented` grants, if it is a token of this vault.
    ///
    /// The file is read each time, so deleting or replacing it takes effect
    /// at once. Anything wrong with the file grants nothing.
    pub fn preset_for(&self, presented: &str) -> Option<Preset> {
        let (entry, stored) = self.load().ok()??;
        let given = Sha256::digest(presented.as_bytes());
        // Compared in constant time.
        bool::from(stored.as_slice().ct_eq(given.as_slice())).then_some(entry.preset)
    }

    /// Make the owner token, unless the vault already has one. The returned
    /// token is not kept anywhere: this is the only time it can be shown.
    pub fn create_owner(&self, wait: Duration) -> Result<Option<Zeroizing<String>>, TokenError> {
        // Two servers starting together must not both make a token.
        let _lock = VaultLock::acquire(&self.root, wait).map_err(TokenError::Lock)?;
        if self.load()?.is_some() {
            return Ok(None);
        }
        let token = new_token()?;
        let created = Timestamp::from_unix_seconds(ids::now_ms()? / 1000);
        let file = TokenFile {
            version: VERSION,
            tokens: vec![Entry {
                name: OWNER.into(),
                preset: Preset::Owner,
                sha256: hex(&Sha256::digest(token.as_bytes())),
                created,
            }],
        };
        let mut text = serde_json::to_string_pretty(&file).map_err(io::Error::other)?;
        text.push('\n');
        self.save(text.as_bytes())?;
        Ok(Some(token))
    }

    /// The owner's entry and its hash, or `None` without a token file.
    fn load(&self) -> Result<Option<(Entry, [u8; 32])>, TokenError> {
        let bytes = match fs::read(self.root.join(TOKENS_FILE)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let invalid = |why: &str| TokenError::Invalid(why.into());
        let file: TokenFile =
            serde_json::from_slice(&bytes).map_err(|e| invalid(&e.to_string()))?;
        if file.version != VERSION {
            return Err(invalid("it was written by another version of Fjord"));
        }
        let Ok([entry]) = <[Entry; 1]>::try_from(file.tokens) else {
            return Err(invalid("it must hold exactly one token, the owner's"));
        };
        if entry.name != OWNER || entry.preset != Preset::Owner {
            return Err(invalid("only the owner token is supported yet"));
        }
        let hash = unhex(&entry.sha256).ok_or_else(|| invalid("a hash is not valid"))?;
        Ok(Some((entry, hash)))
    }

    /// Replace the token file in one step, readable by this user only.
    fn save(&self, contents: &[u8]) -> io::Result<()> {
        let path = self.root.join(TOKENS_FILE);
        let temporary = path.with_extension("json.tmp");
        // Left by a crash, and perhaps with other permissions.
        match fs::remove_file(&temporary) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    }
}

/// A new random token.
fn new_token() -> io::Result<Zeroizing<String>> {
    let mut random = Zeroizing::new([0u8; TOKEN_BYTES]);
    getrandom::fill(random.as_mut_slice()).map_err(|e| io::Error::other(e.to_string()))?;
    // Room for all of it at once, so no partial copy is left behind.
    let length = TOKEN_PREFIX.len() + TOKEN_BYTES.div_ceil(3) * 4;
    let mut token = Zeroizing::new(String::with_capacity(length));
    token.push_str(TOKEN_PREFIX);
    URL_SAFE_NO_PAD.encode_string(random.as_slice(), &mut token);
    Ok(token)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> (tempfile::TempDir, Tokens) {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join(".fjord")).unwrap();
        let tokens = Tokens::of(tmp.path());
        (tmp, tokens)
    }

    fn create(tokens: &Tokens) -> Option<Zeroizing<String>> {
        tokens.create_owner(Duration::ZERO).unwrap()
    }

    #[test]
    fn only_the_hash_is_stored_and_only_once() {
        let (tmp, tokens) = vault();
        assert!(!tokens.exist().unwrap());
        let token = create(&tokens).unwrap();
        assert!(token.starts_with(TOKEN_PREFIX));
        // 32 random bytes in unpadded base64.
        assert_eq!(token.len(), TOKEN_PREFIX.len() + 43);

        let path = tmp.path().join(TOKENS_FILE);
        let stored = fs::read_to_string(&path).unwrap();
        assert!(!stored.contains(&token[TOKEN_PREFIX.len()..]), "{stored}");
        assert!(stored.contains(&hex(&Sha256::digest(token.as_bytes()))));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        assert!(tokens.exist().unwrap());
        assert!(create(&tokens).is_none(), "there is one already");
        assert_eq!(fs::read_to_string(&path).unwrap(), stored);
    }

    #[test]
    fn only_the_token_itself_grants_the_owner_preset() {
        let (tmp, tokens) = vault();
        assert_eq!(tokens.preset_for("anything"), None, "no token yet");
        let token = create(&tokens).unwrap();
        assert_eq!(tokens.preset_for(&token), Some(Preset::Owner));
        let stored = fs::read_to_string(tmp.path().join(TOKENS_FILE)).unwrap();
        let hash = stored.split("\"sha256\": \"").nth(1).unwrap()[..64].to_string();
        for wrong in [
            "",
            TOKEN_PREFIX,
            &token[..token.len() - 1],
            &format!("{}x", token.as_str()),
            &token.to_uppercase(),
            &hash,
        ] {
            assert_eq!(tokens.preset_for(wrong), None, "{wrong}");
        }
        // A deleted token stops working at once, and a new one differs.
        fs::remove_file(tmp.path().join(TOKENS_FILE)).unwrap();
        assert_eq!(tokens.preset_for(&token), None);
        let next = create(&tokens).unwrap();
        assert_ne!(*next, *token);
        assert_eq!(tokens.preset_for(&token), None);
    }

    #[test]
    fn an_unusable_file_grants_nothing_and_is_not_replaced() {
        let (tmp, tokens) = vault();
        let token = create(&tokens).unwrap();
        let path = tmp.path().join(TOKENS_FILE);
        let good = fs::read_to_string(&path).unwrap();
        let second = good.replacen(
            "\"tokens\": [",
            &format!(
                "\"tokens\": [{},",
                &good[good.find("    {").unwrap()..good.rfind("  ]").unwrap()]
            ),
            1,
        );
        for bad in [
            "".to_string(),
            "{".to_string(),
            good.replace("\"version\": 1", "\"version\": 2"),
            good.replace("\"preset\": \"owner\"", "\"preset\": \"reader\""),
            good.replace("\"name\": \"owner\"", "\"name\": \"other\""),
            good.replace("\"sha256\": \"", "\"sha256\": \"zz"),
            good.replace("\"created\"", "\"extra\": 1, \"created\""),
            "{\"version\": 1, \"tokens\": []}".to_string(),
            second,
        ] {
            fs::write(&path, &bad).unwrap();
            assert_eq!(tokens.preset_for(&token), None, "{bad}");
            let err = tokens.exist().unwrap_err();
            assert!(err.to_string().contains("Delete it"), "{err}");
            assert!(tokens.create_owner(Duration::ZERO).is_err(), "{bad}");
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
    }
}
