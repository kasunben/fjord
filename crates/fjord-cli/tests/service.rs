//! `fjord service` tests. None reaches the machine's own service manager: the
//! home folder is a throwaway one, and where a manager is needed a stand-in
//! script comes first on `PATH`.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use common::vault;
use serde_json::Value;

/// A throwaway home folder next to a throwaway vault.
struct Sandbox {
    _tmp: tempfile::TempDir,
    vault: PathBuf,
    home: PathBuf,
    /// Where a stand-in manager keeps its state.
    state: PathBuf,
    /// Comes first on `PATH`.
    bin: PathBuf,
}

fn sandbox() -> Sandbox {
    let (tmp, vault) = vault();
    let home = tmp.path().join("home");
    let state = tmp.path().join("state");
    let bin = tmp.path().join("bin");
    for dir in [&home, &state, &bin] {
        fs::create_dir(dir).unwrap();
    }
    Sandbox {
        _tmp: tmp,
        vault,
        home,
        state,
        bin,
    }
}

impl Sandbox {
    /// `fjord --vault <vault> args`, in this sandbox.
    fn fjord(&self, args: &[&str]) -> Output {
        self.fjord_at(&self.vault, args, &[])
    }

    fn fjord_at(&self, vault: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_fjord"))
            .arg("--vault")
            .arg(vault)
            .args(args)
            .env("HOME", &self.home)
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("FAKE_STATE", &self.state)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    fn status(&self, vault: &Path) -> Value {
        let out = self.fjord_at(vault, &["--json", "service", "status"], &[]);
        assert!(out.status.success(), "{}", stderr(&out));
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// Give the vault the token a service needs to exist already.
    fn token(&self) {
        fjord_mcp::token::Tokens::of(&self.vault)
            .create_owner(std::time::Duration::ZERO)
            .unwrap()
            .expect("a new token");
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn nothing_installed_is_no_error() {
    let sb = sandbox();

    let status = sb.status(&sb.vault);
    assert_eq!(status["installed"], false, "{status}");
    assert_eq!(status["running"], false, "{status}");

    let out = sb.fjord(&["service", "uninstall"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("No background server"), "{out:?}");
}

#[test]
fn a_vault_that_is_gone_can_still_be_asked_about() {
    let sb = sandbox();
    // Neither the folder nor its parent exists.
    let gone = sb.home.join("moved/away/vault");

    let status = sb.status(&gone);
    assert_eq!(status["installed"], false, "{status}");
    let out = sb.fjord_at(&gone, &["service", "uninstall"], &[]);
    assert!(out.status.success(), "{}", stderr(&out));

    // Installing is another matter: there is nothing to serve.
    let out = sb.fjord_at(&gone, &["service", "install"], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert_eq!(fs::read_dir(&sb.home).unwrap().count(), 0);
}

#[test]
fn install_waits_for_a_token_a_person_has_seen() {
    let sb = sandbox();
    // No token yet, and no terminal in a service to show a new one on.
    let out = sb.fjord(&["service", "install"]);
    assert_eq!(out.status.code(), Some(6), "{}", stderr(&out));
    assert!(stderr(&out).contains("serve --http"), "{}", stderr(&out));
    // Refused before anything was written.
    assert_eq!(fs::read_dir(&sb.home).unwrap().count(), 0);
}

#[test]
fn install_stays_on_loopback_and_on_a_fixed_port() {
    let sb = sandbox();
    sb.token();
    for address in ["0.0.0.0:8742", "192.0.2.1:8742", "127.0.0.1:0", "[::]:8742"] {
        let out = sb.fjord(&["service", "install", "--http", address]);
        assert_eq!(out.status.code(), Some(2), "{address}: {}", stderr(&out));
    }
    // Refused before anything was written.
    assert_eq!(fs::read_dir(&sb.home).unwrap().count(), 0);
}

#[cfg(target_os = "macos")]
mod launchd {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A `launchctl` that keeps what it has loaded in `$FAKE_STATE`:
    /// `loaded` holds the loaded service's state, `refuse_bootout` and
    /// `refuse_bootstrap` make those verbs fail, `calls` logs every call,
    /// and `FAKE_LINGER=n` keeps a booted-out service loaded for `n` more
    /// `print`s, during which `bootstrap` fails as launchd's does.
    const LAUNCHCTL: &str = r#"#!/bin/sh
d="$FAKE_STATE"
echo "$*" >> "$d/calls"
case "$1" in
print)
    if [ -e "$d/lingering" ]; then
        n=$(cat "$d/lingering")
        if [ "$n" -gt 0 ]; then
            echo $((n - 1)) > "$d/lingering"
            printf 'x = {\n\tstate = running\n}\n'
            exit 0
        fi
        rm -f "$d/lingering" "$d/loaded"
    fi
    [ -e "$d/loaded" ] || { echo "Could not find service" >&2; exit 113; }
    printf 'x = {\n\tstate = %s\n}\n' "$(cat "$d/loaded")"
    ;;
bootout)
    [ -e "$d/refuse_bootout" ] && { echo "Boot-out failed: 5: Input/output error" >&2; exit 5; }
    [ -e "$d/loaded" ] || exit 113
    echo "${FAKE_LINGER:-0}" > "$d/lingering"
    ;;
bootstrap)
    [ -e "$d/refuse_bootstrap" ] && { echo "Bootstrap failed: 5: Input/output error" >&2; exit 5; }
    [ -e "$d/lingering" ] && { echo "Bootstrap failed: 5: Input/output error" >&2; exit 5; }
    echo running > "$d/loaded"
    ;;
*) exit 64 ;;
esac
"#;

    fn with_launchd() -> Sandbox {
        let sb = sandbox();
        let script = sb.bin.join("launchctl");
        fs::write(&script, LAUNCHCTL).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        sb.token();
        sb
    }

    impl Sandbox {
        fn loaded(&self) -> Option<String> {
            fs::read_to_string(self.state.join("loaded"))
                .ok()
                .map(|s| s.trim().to_owned())
        }

        fn set(&self, flag: &str, contents: &str) {
            fs::write(self.state.join(flag), contents).unwrap();
        }

        fn unset(&self, flag: &str) {
            let _ = fs::remove_file(self.state.join(flag));
        }

        /// The one definition in the sandbox's `~/Library/LaunchAgents`.
        fn definition(&self) -> Option<PathBuf> {
            fs::read_dir(self.home.join("Library/LaunchAgents"))
                .ok()?
                .map(|e| e.unwrap().path())
                .next()
        }

        fn install(&self, address: &str, env: &[(&str, &str)]) -> Output {
            self.fjord_at(&self.vault, &["service", "install", "--http", address], env)
        }
    }

    #[test]
    fn a_service_lives_from_install_to_uninstall() {
        let sb = with_launchd();

        let out = sb.install("127.0.0.1:18742", &[]);
        assert!(out.status.success(), "{}", stderr(&out));
        let plist = sb.definition().expect("a definition");
        assert!(fs::read_to_string(&plist).unwrap().contains("18742"));
        assert_eq!(sb.loaded().as_deref(), Some("running"));
        let status = sb.status(&sb.vault);
        assert_eq!(status["installed"], true, "{status}");
        assert_eq!(status["running"], true, "{status}");

        // Loaded is not running: a crashed server awaiting its restart is not.
        sb.set("loaded", "not running");
        let status = sb.status(&sb.vault);
        assert_eq!(status["installed"], true, "{status}");
        assert_eq!(status["running"], false, "{status}");
        assert_eq!(status["state"], "not running", "{status}");
        let out = sb.fjord(&["service", "status"]);
        assert!(stdout(&out).contains("not running"), "{out:?}");
        sb.set("loaded", "running");

        let out = sb.fjord(&["service", "uninstall"]);
        assert!(out.status.success(), "{}", stderr(&out));
        assert!(!plist.exists());
        assert_eq!(sb.loaded(), None);
        let status = sb.status(&sb.vault);
        assert_eq!(status["installed"], false, "{status}");
    }

    #[test]
    fn uninstall_keeps_the_definition_of_a_server_it_could_not_stop() {
        let sb = with_launchd();
        assert!(sb.install("127.0.0.1:18742", &[]).status.success());
        let plist = sb.definition().unwrap();

        // Removing the definition now would leave the server running with
        // nothing to find it by.
        sb.set("refuse_bootout", "");
        let out = sb.fjord(&["service", "uninstall"]);
        assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
        assert!(stderr(&out).contains("stays at"), "{}", stderr(&out));
        assert!(plist.exists());
        assert_eq!(sb.loaded().as_deref(), Some("running"));
        assert_eq!(sb.status(&sb.vault)["installed"], true);

        sb.unset("refuse_bootout");
        let out = sb.fjord(&["service", "uninstall"]);
        assert!(out.status.success(), "{}", stderr(&out));
        assert!(!plist.exists());
        assert_eq!(sb.loaded(), None);
    }

    #[test]
    fn a_definition_that_will_not_load_is_not_left_behind() {
        let sb = with_launchd();

        // A first install: nothing was there, so nothing is left.
        sb.set("refuse_bootstrap", "");
        let out = sb.install("127.0.0.1:18742", &[]);
        assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
        assert!(stderr(&out).contains("removed again"), "{}", stderr(&out));
        assert!(sb.definition().is_none());
        assert_eq!(sb.status(&sb.vault)["installed"], false);

        // A reinstall: the definition that ran is put back.
        sb.unset("refuse_bootstrap");
        assert!(sb.install("127.0.0.1:18742", &[]).status.success());
        let plist = sb.definition().unwrap();
        let before = fs::read_to_string(&plist).unwrap();
        sb.set("refuse_bootstrap", "");
        let out = sb.install("127.0.0.1:18743", &[]);
        assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
        assert!(stderr(&out).contains("is back"), "{}", stderr(&out));
        assert_eq!(fs::read_to_string(&plist).unwrap(), before);
        assert!(before.contains("18742") && !before.contains("18743"));
    }

    #[test]
    fn installing_again_waits_for_launchd_to_let_go_of_the_old_server() {
        let sb = with_launchd();
        assert!(sb.install("127.0.0.1:18742", &[]).status.success());

        // launchd holds the booted-out server for a moment, and refuses to
        // load a new one meanwhile.
        let out = sb.install("127.0.0.1:18743", &[("FAKE_LINGER", "3")]);
        assert!(out.status.success(), "{}", stderr(&out));
        assert!(
            fs::read_to_string(sb.definition().unwrap())
                .unwrap()
                .contains("18743")
        );
        assert_eq!(sb.loaded().as_deref(), Some("running"));
    }
}
