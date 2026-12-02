//! `fjord service` (`docs/CLI.md` §5, `SPEC.md` §1.4): run the MCP HTTP
//! server in the background with launchd (macOS) or systemd (Linux).
//!
//! Definitions name the server after the vault, so one vault has one
//! service. Nothing about the server's address, path or logs leaves this
//! machine, and no note content or token is ever written to a definition.

use std::{
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use clap::{Args, Subcommand};
use fjord_git::Vault;
use fjord_mcp::{
    http::{DEFAULT_ADDR, check_address, stop_wait},
    token::Tokens,
};

use crate::Globals;

/// How long a definition waits for the server's own stop wait, in seconds,
/// when the manager needs a whole number: one second over, to be the last
/// one to give up.
const STOP_SLACK_SECS: u64 = 1;

/// Seconds more than a server's kill timeout that launchd gets to finish
/// unloading it, before `fjord service` gives up waiting.
const UNLOAD_SLACK_SECS: u64 = 5;

/// Arguments for `fjord service`.
#[derive(Debug, Args)]
pub struct ServiceArgs {
    #[command(subcommand)]
    command: ServiceCommand,
}

#[derive(Debug, Subcommand)]
enum ServiceCommand {
    /// Run the MCP server in the background, and start it at login.
    Install(InstallArgs),
    /// Stop the background server and remove its definition.
    Uninstall,
    /// Say whether the background server is installed, and whether it runs.
    Status,
}

/// Arguments for `fjord service install`.
#[derive(Debug, Args)]
struct InstallArgs {
    /// Serve over HTTP on this address; loopback only. Needs a fixed port.
    #[arg(
        long,
        value_name = "ADDR",
        num_args = 0..=1,
        default_missing_value = "127.0.0.1:8742"
    )]
    http: Option<SocketAddr>,
}

/// What runs background services on this machine. Every command handles
/// both, though only the host's own is ever made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "only the host's manager is made, both are handled"
)]
enum Manager {
    /// macOS: a user agent in `~/Library/LaunchAgents`, per user at login.
    Launchd,
    /// Linux: a unit in `~/.config/systemd/user`, per user at login.
    Systemd,
}

impl Manager {
    fn current() -> Result<Self> {
        #[cfg(target_os = "macos")]
        {
            Ok(Self::Launchd)
        }
        #[cfg(target_os = "linux")]
        {
            Ok(Self::Systemd)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            bail!("running Fjord in the background is supported on macOS and Linux only")
        }
    }
}

/// Everything a definition needs, decided at install.
#[derive(Debug)]
struct Target {
    /// The canonical vault root.
    root: PathBuf,
    /// This `fjord` binary, so the service runs the same program the
    /// installer used. Update with `fjord service install` again.
    exe: PathBuf,
    /// Eight hex digits of the root, so one vault has one service and the
    /// name never depends on the folder's spelling outside the root.
    slug: String,
    /// Where the server listens. Always loopback.
    addr: SocketAddr,
    /// `FJORD_LOCK_WAIT_MS` the service is given, so its stop wait and the
    /// definition's timeout agree.
    lock_wait_ms: u64,
    /// Seconds a manager must allow the server before killing it.
    stop_secs: u64,
}

impl Target {
    fn new(root: PathBuf, addr: SocketAddr) -> Result<Self> {
        let exe = std::env::current_exe().context("cannot find this fjord program")?;
        let (lock_wait_ms, stop_secs) = timings();
        Ok(Self {
            slug: slug_of(&root),
            root,
            exe,
            addr,
            lock_wait_ms,
            stop_secs,
        })
    }

    /// A target to find a service by, not to install one: its name and its
    /// definition's place depend on the root alone, so the address stays the
    /// default.
    fn named(root: &Path) -> Self {
        let (lock_wait_ms, stop_secs) = timings();
        Self {
            root: root.to_path_buf(),
            exe: std::env::current_exe().unwrap_or_default(),
            slug: slug_of(root),
            addr: DEFAULT_ADDR,
            lock_wait_ms,
            stop_secs,
        }
    }

    /// What the service runs: `fjord --vault <root> serve --http <addr>`.
    fn program_args(&self) -> Vec<String> {
        vec![
            self.exe.display().to_string(),
            "--vault".into(),
            self.root.display().to_string(),
            "serve".into(),
            "--http".into(),
            self.addr.to_string(),
        ]
    }

    /// Where the server's own standard output and error go. `.fjord/` is
    /// gitignored and its logs hold only the server's few plain messages.
    fn out_log(&self) -> PathBuf {
        self.root.join(".fjord/service.out.log")
    }

    fn err_log(&self) -> PathBuf {
        self.root.join(".fjord/service.err.log")
    }

    /// The launchd label, or the systemd unit name without its suffix.
    fn service_name(&self) -> String {
        format!("dev.fjord.server-{}", self.slug)
    }

    fn unit_name(&self) -> String {
        format!("fjord-{}.service", self.slug)
    }

    /// Where this machine keeps the definition for this service.
    fn definition_path(&self) -> Result<PathBuf> {
        let home = home()?;
        match Manager::current()? {
            Manager::Launchd => Ok(home
                .join("Library/LaunchAgents")
                .join(format!("{}.plist", self.service_name()))),
            Manager::Systemd => Ok(home.join(".config/systemd/user").join(self.unit_name())),
        }
    }
}

/// What a definition needs of the server's timing: its lock wait in
/// milliseconds (`FJORD_LOCK_WAIT_MS`), and the seconds a manager must allow
/// it before a kill. The stop wait is rounded up to a whole second and one
/// more is added, so the manager kills the server only after it gave up
/// itself.
fn timings() -> (u64, u64) {
    let lock_wait = fjord_git::wait_from_env();
    let stop_secs = stop_wait(lock_wait)
        .as_millis()
        .div_ceil(1_000)
        .saturating_add(u128::from(STOP_SLACK_SECS))
        .min(u64::MAX as u128) as u64;
    let lock_wait_ms = lock_wait.as_millis().min(u64::MAX as u128) as u64;
    (lock_wait_ms, stop_secs)
}

/// Eight hex digits that name this vault among the others on one machine.
/// FNV-1a: any stable hash would do; nothing here is secret or contested.
fn slug_of(root: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in root.as_os_str().as_encoded_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")[..8].to_owned()
}

fn home() -> Result<PathBuf> {
    let home =
        std::env::var_os("HOME").context("HOME is not set: cannot find this user's folders")?;
    Ok(PathBuf::from(home))
}

/// Run `fjord service`.
pub fn run(args: ServiceArgs, globals: Globals) -> Result<()> {
    match args.command {
        ServiceCommand::Install(args) => install(open_root(&globals)?, args, &globals),
        // A service outlives its vault's folder: when the folder is moved or
        // deleted, `uninstall` and `status` still find it by the path given.
        ServiceCommand::Uninstall => uninstall(&root_or_gone(&globals)?, &globals),
        ServiceCommand::Status => status(&root_or_gone(&globals)?, &globals),
    }
}

/// The canonical root of the vault asked for.
fn open_root(globals: &Globals) -> Result<PathBuf> {
    let found = Vault::open(globals.vault.as_deref())?;
    found
        .root
        .canonicalize()
        .with_context(|| format!("cannot open {}", found.root.display()))
}

/// The vault's root, or, when it cannot be opened and `--vault` named it, the
/// place it was.
fn root_or_gone(globals: &Globals) -> Result<PathBuf> {
    match open_root(globals) {
        Ok(root) => Ok(root),
        Err(err) => match globals.vault.as_deref().and_then(gone_root) {
            Some(root) => Ok(root),
            None => Err(err),
        },
    }
}

/// Where a vault's folder was, spelled as it was at install: the nearest
/// folder above it that exists, made canonical, and the rest of the path as
/// given.
fn gone_root(path: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(path).ok()?;
    let mut rest = Vec::new();
    let mut here = absolute.as_path();
    loop {
        if let Ok(real) = here.canonicalize() {
            return Some(rest.iter().rev().fold(real, |path, part| path.join(part)));
        }
        rest.push(here.file_name()?);
        here = here.parent()?;
    }
}

fn install(root: PathBuf, args: InstallArgs, globals: &Globals) -> Result<()> {
    let addr = args.http.unwrap_or(DEFAULT_ADDR);
    if addr.port() == 0 {
        return Err(crate::UsageError(
            "the background server needs a fixed port; give one, such as 127.0.0.1:8742".into(),
        )
        .into());
    }
    // A background server is never given --expose: it stays on loopback.
    check_address(addr, false).map_err(|e| crate::UsageError(e.to_string()))?;
    // Neither a plist nor a unit can hold a control character, and a path
    // changed to fit would name a folder that is not there.
    if root.to_string_lossy().chars().any(char::is_control) {
        bail!(
            "the vault's path has a control character, which a service definition cannot hold: {root:?}"
        );
    }
    // A server with no token refuses to start without a terminal to show
    // the first one in; say so now rather than crash-loop.
    if !Tokens::of(&root).exist()? {
        return Err(crate::NeedsSetup(format!(
            "this vault has no owner token yet, and a new one is shown only in a terminal. \
             Run `fjord --vault '{}' serve --http` in a terminal once, then install again.",
            root.display()
        ))
        .into());
    }
    let target = Target::new(root, addr)?;
    fs::create_dir_all(target.root.join(".fjord"))
        .context("cannot make .fjord for the server's logs")?;
    let path = target.definition_path()?;
    // What a definition that will not load must give way back to.
    let previous = fs::read(&path).ok();
    let reinstalled = previous.is_some();
    let dir = path.parent().context("the definition has no folder")?;
    fs::create_dir_all(dir)
        .with_context(|| format!("cannot make the definitions folder {}", dir.display()))?;
    let manager = Manager::current()?;
    let contents = match manager {
        Manager::Launchd => render_plist(&target),
        Manager::Systemd => render_unit(&target),
    };
    fs::write(&path, contents)
        .with_context(|| format!("cannot write the service definition to {}", path.display()))?;
    let loaded = match manager {
        Manager::Launchd => load_launchd(&target),
        Manager::Systemd => load_systemd(&target),
    };
    if let Err(err) = loaded {
        return Err(roll_back(manager, &target, &path, previous, err));
    }
    if !globals.quiet {
        println!(
            "{} the background server: it starts at login, restarts if it \
             crashes, and answers on http://{addr}/mcp.\n\
             Definition: {}\n\
             Logs:       {} and {}\n\
             To change the address or move to a new fjord program, install again.",
            if reinstalled { "Replaced" } else { "Installed" },
            path.display(),
            target.out_log().display(),
            target.err_log().display(),
        );
    }
    Ok(())
}

/// Put the definitions folder back as it was when a definition would not
/// load: a new one that never ran is removed, so it is not tried at every
/// login, and an older one that did is restored. Returns the error to report.
fn roll_back(
    manager: Manager,
    target: &Target,
    path: &Path,
    previous: Option<Vec<u8>>,
    err: anyhow::Error,
) -> anyhow::Error {
    let undone = match &previous {
        Some(old) => fs::write(path, old),
        None => fs::remove_file(path),
    };
    // Best effort: the manager already refused once.
    match manager {
        Manager::Launchd => {
            if previous.is_some() {
                let _ = load_launchd(target);
            }
        }
        Manager::Systemd => {
            if previous.is_none() {
                let _ = tool(
                    "systemctl",
                    &["--user", "disable", "--now", &target.unit_name()],
                );
            }
            let _ = tool("systemctl", &["--user", "daemon-reload"]);
        }
    }
    let said = match (undone, previous.is_some()) {
        (Ok(()), true) => format!("the earlier definition is back at {}", path.display()),
        (Ok(()), false) => "the new definition was removed again".to_owned(),
        (Err(e), _) => format!("{} could not be put back as it was ({e})", path.display()),
    };
    err.context(said)
}

fn uninstall(root: &Path, globals: &Globals) -> Result<()> {
    let target = Target::named(root);
    let path = target.definition_path()?;
    if !path.exists() {
        if !globals.quiet {
            println!(
                "No background server is installed for the vault at {}.",
                root.display()
            );
        }
        return Ok(());
    }
    let manager = Manager::current()?;
    // The definition goes only once the server is down: removed first, a
    // server that would not stop would run on with nothing left to find it
    // by, and neither `status` nor `uninstall` could reach it again.
    let stopped = match manager {
        Manager::Launchd => stop_launchd(&target),
        Manager::Systemd => stop_systemd(&target),
    };
    stopped.with_context(|| {
        format!(
            "the background server could not be stopped, so its definition stays at {}: \
             fix that and run `fjord service uninstall` again",
            path.display()
        )
    })?;
    fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))?;
    if manager == Manager::Systemd {
        // systemd forgets the unit only when it reloads, and the file must be
        // gone by then.
        tool_ok("systemctl", &["--user", "daemon-reload"])
            .context("the definition is removed, but systemd would not reload")?;
    }
    if !globals.quiet {
        println!(
            "Removed the background server for this vault ({}).",
            path.display()
        );
    }
    Ok(())
}

fn status(root: &Path, globals: &Globals) -> Result<()> {
    let target = Target::named(root);
    let path = target.definition_path()?;
    let installed = path.exists();
    let manager = Manager::current()?;
    let (running, state) = if !installed {
        (false, None)
    } else {
        match manager {
            Manager::Launchd => print_launchd(&target),
            Manager::Systemd => {
                let state = systemctl_out("is-active", &target).unwrap_or_default();
                (state == "active", (!state.is_empty()).then_some(state))
            }
        }
    };
    if globals.json {
        let report = serde_json::json!({
            "manager": match manager { Manager::Launchd => "launchd", Manager::Systemd => "systemd" },
            "installed": installed,
            "running": running,
            "state": state,
            "definition": path.display().to_string(),
        });
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    if globals.quiet {
        // Quiet prints only errors; there is none.
        return Ok(());
    }
    if !installed {
        println!(
            "No background server is installed for the vault at {}. Run `fjord service install`.",
            root.display()
        );
    } else if running {
        println!(
            "The background server is installed and running. Definition: {}",
            path.display()
        );
    } else {
        println!(
            "The background server is installed but not running (state: {}). Load it again \
             with `fjord service install`, or remove it with `fjord service uninstall`.",
            state.as_deref().unwrap_or("not loaded")
        );
    }
    Ok(())
}

/// Load the service. A server of an older definition must be down first, or
/// the new one does not take effect (and launchd refuses to load it twice).
fn load_launchd(target: &Target) -> Result<()> {
    stop_launchd(target)?;
    let domain = launchd_domain()?;
    let path = target.definition_path()?;
    tool_ok(
        "launchctl",
        &["bootstrap", &domain, &path.display().to_string()],
    )
    .context("launchd would not load the definition")?;
    Ok(())
}

/// Take the service down, if launchd has it loaded. An error means launchd
/// would not, so the server may run on.
fn stop_launchd(target: &Target) -> Result<()> {
    let name = launchd_name(target)?;
    // Never loaded, or already unloaded: nothing to stop.
    if launchd_print(&name)?.is_none() {
        return Ok(());
    }
    tool_ok("launchctl", &["bootout", &name]).context("launchd would not stop the server")?;
    // `bootout` can return while the server is still being taken down, and
    // loading a service launchd still holds fails: wait until it lets go, as
    // long as the server may take to stop and a few seconds over.
    let patience = Duration::from_secs(target.stop_secs.saturating_add(UNLOAD_SLACK_SECS));
    let deadline = Instant::now() + patience;
    while launchd_print(&name)?.is_some() {
        if Instant::now() >= deadline {
            bail!(
                "launchd still holds the server {} s after it was told to stop",
                patience.as_secs()
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Whether launchd is running the service, and its state: `launchctl print`
/// succeeds for any loaded service, including one that is `not running`, so
/// only the state tells whether it runs.
fn print_launchd(target: &Target) -> (bool, Option<String>) {
    match launchd_name(target).and_then(|name| launchd_print(&name)) {
        Ok(Some(text)) => launchd_report(&text),
        _ => (false, None),
    }
}

/// `gui/<uid>/<label>`: how launchd names this service.
fn launchd_name(target: &Target) -> Result<String> {
    Ok(format!("{}/{}", launchd_domain()?, target.service_name()))
}

/// What `launchctl print` says of a service, or `None` when launchd does not
/// have it loaded.
fn launchd_print(name: &str) -> Result<Option<String>> {
    let out = tool("launchctl", &["print", name])?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// Read what `launchctl print` said of a loaded service: whether it runs,
/// and its own `state = ...` line, the first one. Later ones (an endpoint's
/// `state = active`, `job state = ...`) are not the service's.
fn launchd_report(print: &str) -> (bool, Option<String>) {
    let state = print
        .lines()
        .find_map(|line| line.trim().strip_prefix("state = ").map(str::trim))
        .map(str::to_owned);
    (state.as_deref() == Some("running"), state)
}

/// `gui/<uid>`: launchd's per-login domain, where user agents start at login.
#[cfg(unix)]
fn launchd_domain() -> Result<String> {
    use std::os::unix::fs::MetadataExt as _;

    let home = home()?;
    let meta = fs::metadata(&home).context("cannot read this user's home folder")?;
    Ok(format!("gui/{}", meta.uid()))
}

#[cfg(not(unix))]
fn launchd_domain() -> Result<String> {
    bail!("launchd runs on macOS only")
}

fn load_systemd(target: &Target) -> Result<()> {
    let unit = target.unit_name();
    let was_running = systemctl_out("is-active", target).is_some_and(|s| s == "active");
    tool_ok("systemctl", &["--user", "daemon-reload"]).context("systemd would not reload")?;
    tool_ok("systemctl", &["--user", "enable", "--now", &unit])
        .context("systemd would not enable and start the server")?;
    if was_running {
        // `enable --now` leaves a running service alone: restart it so the
        // replaced definition takes effect.
        tool_ok("systemctl", &["--user", "restart", &unit])
            .context("systemd would not restart the server")?;
    }
    Ok(())
}

/// Take the service down and stop it starting at login. An error means the
/// server may still run: systemd would not stop it, or cannot say.
fn stop_systemd(target: &Target) -> Result<()> {
    let unit = target.unit_name();
    let Err(refused) = tool_ok("systemctl", &["--user", "disable", "--now", &unit]) else {
        return Ok(());
    };
    // A unit that is down already is no reason to refuse; one that may be
    // up, or a manager that cannot be asked, is.
    match systemctl_out("is-active", target).as_deref() {
        Some("inactive" | "failed") => Ok(()),
        _ => Err(refused.context("systemd would not stop the server")),
    }
}

fn systemctl_out(verb: &str, target: &Target) -> Option<String> {
    let out = Command::new("systemctl")
        .args(["--user", verb, &target.unit_name()])
        .output()
        .ok()?;
    // is-active and is-enabled answer with a single word on stdout and
    // grumble on stderr when the unit is unknown; only the word matters.
    let _ = out.status;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Run a program with its arguments given as an array, never through a
/// shell, and say what came back on failure.
fn tool_ok(prog: &str, args: &[&str]) -> Result<()> {
    let out = tool(prog, args)?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let reason = err
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no reason given");
    bail!("{prog} {} failed: {reason}", args.join(" "))
}

fn tool(prog: &str, args: &[&str]) -> Result<std::process::Output> {
    Command::new(prog)
        .args(args)
        .output()
        .with_context(|| format!("cannot run {prog}"))
}

/// A launchd user agent. `KeepAlive.SuccessfulExit=false` restarts the
/// server when it crashes but not when it stops well; `ExitTimeOut` gives
/// it the stop wait before killing it (`docs/CLI.md` §5). launchd cannot
/// tell one failing exit from another, so a server that exits wanting a
/// person (see [`crate::EXIT_SETUP`]) is tried again every few seconds, and
/// starts by itself once the person has set it up.
fn render_plist(target: &Target) -> String {
    let item = |arg: &str| format!("\t\t<string>{}</string>", xml_escape(arg));
    let out = target.out_log();
    let err = target.err_log();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         {}\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         \t<key>KeepAlive</key>\n\
         \t<dict>\n\
         \t\t<key>SuccessfulExit</key>\n\
         \t\t<false/>\n\
         \t</dict>\n\
         \t<key>ExitTimeOut</key>\n\
         \t<integer>{}</integer>\n\
         \t<key>WorkingDirectory</key>\n\
         \t<string>{}</string>\n\
         \t<key>EnvironmentVariables</key>\n\
         \t<dict>\n\
         \t\t<key>FJORD_LOCK_WAIT_MS</key>\n\
         \t\t<string>{}</string>\n\
         \t</dict>\n\
         \t<key>StandardOutPath</key>\n\
         \t<string>{}</string>\n\
         \t<key>StandardErrorPath</key>\n\
         \t<string>{}</string>\n\
         </dict>\n\
         </plist>\n",
        xml_escape(&target.service_name()),
        target
            .program_args()
            .iter()
            .map(|arg| item(arg))
            .collect::<Vec<_>>()
            .join("\n"),
        target.stop_secs,
        xml_escape(&target.root.display().to_string()),
        target.lock_wait_ms,
        xml_escape(&out.display().to_string()),
        xml_escape(&err.display().to_string()),
    )
}

/// A systemd user unit. `Restart=on-failure` restarts the server when it
/// crashes, but not when it exits to say a person must set something up
/// first (a revoked token, with no terminal to show a new one on):
/// restarting every few seconds would only fill the log. `TimeoutStopSec`
/// gives it the stop wait before killing it (`docs/CLI.md` §5).
fn render_unit(target: &Target) -> String {
    format!(
        "[Unit]\n\
         Description=Fjord MCP server for the vault at {}\n\
         \n\
         [Service]\n\
         ExecStart={}\n\
         WorkingDirectory={}\n\
         Restart=on-failure\n\
         RestartPreventExitStatus={}\n\
         RestartSec=5\n\
         TimeoutStopSec={}\n\
         Environment=FJORD_LOCK_WAIT_MS={}\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        systemd_path(&target.root.display().to_string()),
        target
            .program_args()
            .iter()
            .map(|arg| systemd_quote(arg))
            .collect::<Vec<_>>()
            .join(" "),
        systemd_path(&target.root.display().to_string()),
        crate::EXIT_SETUP,
        target.stop_secs,
        target.lock_wait_ms,
    )
}

/// `&`, `<` and `>` cannot stand alone in XML, and no path may end a tag.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// systemd splits `ExecStart` like a shell command line: double quotes keep
/// a token together, and `\` or `"` inside one must be escaped. Quotes do
/// not stop systemd reading `%` as a specifier (`%h`, `%n`) or `$` as a
/// variable (`$HOME`): a literal one is written `%%` or `$$`. Control
/// characters cannot stand in a unit file at all.
fn systemd_quote(token: &str) -> String {
    let mut out = String::with_capacity(token.len() + 2);
    out.push('"');
    for c in token.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' | '$' => {
                out.push(c);
                out.push(c);
            }
            c if c.is_control() => out.push('?'),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A path in a setting that takes the rest of the line as it stands, such as
/// `WorkingDirectory=` or `Description=`: quotes are not stripped there, so
/// none are written, and a unit file has one line per setting, so a path
/// must not pretend to be more. Specifiers still apply: `%` is written `%%`.
fn systemd_path(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '%' => out.push_str("%%"),
            c if c.is_control() => out.push('?'),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Command {
        #[command(subcommand)]
        command: ServiceCommand,
    }

    fn target(addr: &str) -> Target {
        Target {
            root: "/home/me/My Vault".into(),
            exe: "/usr/local/bin/fjord".into(),
            slug: "00112233".into(),
            addr: addr.parse().unwrap(),
            lock_wait_ms: 10_000,
            stop_secs: 71,
        }
    }

    #[test]
    fn install_takes_an_optional_loopback_address() {
        let parse = |line: &[&str]| match Command::try_parse_from(line).unwrap().command {
            ServiceCommand::Install(a) => a.http,
            _ => panic!("not install"),
        };
        assert_eq!(parse(&["svc", "install"]), None);
        assert_eq!(parse(&["svc", "install", "--http"]), Some(DEFAULT_ADDR));
        assert_eq!(
            parse(&["svc", "install", "--http", "[::1]:9000"]),
            Some("[::1]:9000".parse().unwrap())
        );
    }

    #[test]
    fn the_slug_names_a_root_and_only_a_root() {
        let same = (
            slug_of(Path::new("/vault/a")),
            slug_of(Path::new("/vault/a")),
        );
        assert_eq!(same.0, same.1);
        assert_ne!(
            slug_of(Path::new("/vault/a")),
            slug_of(Path::new("/vault/b"))
        );
        assert_eq!(slug_of(Path::new("/vault/a")).len(), 8);
        assert!(
            slug_of(Path::new("/vault/a"))
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
        );
    }

    #[test]
    fn the_default_stop_wait_leaves_the_server_last_to_give_up() {
        let t = Target::new("/v".into(), DEFAULT_ADDR).unwrap();
        let server = stop_wait(Duration::from_millis(t.lock_wait_ms));
        assert!(
            Duration::from_secs(t.stop_secs) > server,
            "{} s must outlast {server:?}",
            t.stop_secs
        );
    }

    #[test]
    fn the_plist_keeps_the_server_at_login_and_gives_it_its_stop_wait() {
        let plist = render_plist(&target("127.0.0.1:8742"));
        // Real tabs, not the letters: plutil would call the rest garbage.
        assert!(!plist.contains(r"\t"));
        assert!(plist.contains("\t<key>RunAtLoad</key>"));
        assert!(plist.contains("<key>SuccessfulExit</key>"));
        assert!(plist.contains("<integer>71</integer>"));
        assert!(plist.contains("<string>/usr/local/bin/fjord</string>"));
        assert!(plist.contains("<string>--vault</string>"));
        assert!(plist.contains("<string>127.0.0.1:8742</string>"));
        assert!(plist.contains("dev.fjord.server-00112233"));
        // A path with a space stands; one with markup cannot fake a tag.
        assert!(plist.contains("<string>/home/me/My Vault</string>"));
        assert!(
            !render_plist(&{
                let mut t = target("127.0.0.1:8742");
                t.root = "/v</string><key>x</key>".into();
                t
            })
            .contains("<key>x</key>")
        );
    }

    #[test]
    fn the_unit_quotes_paths_and_restarts_only_on_failure() {
        let unit = render_unit(&target("127.0.0.1:8742"));
        assert!(unit.contains("Restart=on-failure"));
        // Not for a server that wants a person: no restart can give it a token.
        assert!(unit.contains("RestartPreventExitStatus=6\n"));
        assert!(unit.contains("TimeoutStopSec=71"));
        assert!(unit.contains("WantedBy=default.target"));
        assert!(unit.contains("ExecStart=\"/usr/local/bin/fjord\" \"--vault\" \"/home/me/My Vault\" \"serve\" \"--http\" \"127.0.0.1:8742\""));
        // A wild path stays one line and one ExecStart.
        let wild = render_unit(&{
            let mut t = target("127.0.0.1:8742");
            t.root = "a\nb\\c\"d".into();
            t
        });
        assert_eq!(
            wild.lines().filter(|l| l.starts_with("ExecStart=")).count(),
            1
        );
        assert!(wild.lines().all(|l| !l.starts_with('"')));
        assert!(wild.contains(r#""a?b\\c\"d""#));
    }

    #[test]
    fn the_unit_keeps_systemd_from_reading_a_path_as_markup() {
        let unit = render_unit(&target("127.0.0.1:8742"));
        // WorkingDirectory takes the line as it stands: quotes would be part
        // of the path, so there are none, and a space needs none.
        assert!(unit.contains("\nWorkingDirectory=/home/me/My Vault\n"));
        assert!(unit.contains("Description=Fjord MCP server for the vault at /home/me/My Vault\n"));

        // `%` is a specifier and `$` a variable even inside quotes.
        let odd = render_unit(&{
            let mut t = target("127.0.0.1:8742");
            t.root = "/v/100%h/$HOME".into();
            t
        });
        assert!(odd.contains("\"/v/100%%h/$$HOME\""), "{odd}");
        assert!(
            odd.contains("\nWorkingDirectory=/v/100%%h/$HOME\n"),
            "{odd}"
        );
        assert!(odd.contains("vault at /v/100%%h/$HOME\n"), "{odd}");
        // No bare `%` is left anywhere in the unit.
        assert!(!odd.replace("%%", "").contains('%'), "{odd}");
    }

    #[test]
    fn a_loaded_service_runs_only_when_launchd_says_running() {
        // Shaped like `launchctl print gui/<uid>/<label>`: the service's own
        // state comes first, an endpoint's and the job's come after it.
        let print = |state: &str| {
            format!(
                "gui/501/dev.fjord.server-00112233 = {{\n\tactive count = 0\n\
                 \ttype = LaunchAgent\n\tstate = {state}\n\n\tendpoints = {{\n\
                 \t\t\"x\" = {{\n\t\t\tstate = active\n\t\t}}\n\t}}\n\
                 \tjob state = exited\n}}\n"
            )
        };
        assert_eq!(
            launchd_report(&print("running")),
            (true, Some("running".into()))
        );
        // Loaded but idle, crashed and waiting to start: not running.
        for state in ["not running", "waiting", "spawn scheduled"] {
            assert_eq!(launchd_report(&print(state)), (false, Some(state.into())));
        }
        // No state line of its own (a `job state` is not one): not running.
        assert_eq!(launchd_report("\tjob state = running\n"), (false, None));
    }

    #[cfg(unix)]
    #[test]
    fn a_gone_vault_is_spelled_as_it_was_when_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().canonicalize().unwrap();

        // Only the folders above it are left.
        assert_eq!(gone_root(&tmp.path().join("a/b")), Some(top.join("a/b")));

        // A symlink in the path is spelled through, as `canonicalize` did
        // for the root that was installed.
        fs::create_dir(top.join("real")).unwrap();
        std::os::unix::fs::symlink(top.join("real"), top.join("link")).unwrap();
        assert_eq!(
            gone_root(&top.join("link/vault")),
            Some(top.join("real/vault"))
        );

        // One that is there is just made canonical.
        assert_eq!(gone_root(&top.join("link")), Some(top.join("real")));
    }

    #[test]
    fn the_service_names_the_server_after_its_vault() {
        let t = target("127.0.0.1:8742");
        assert_eq!(t.service_name(), "dev.fjord.server-00112233");
        assert_eq!(t.unit_name(), "fjord-00112233.service");
    }
}
