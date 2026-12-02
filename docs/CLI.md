# Fjord — CLI Reference

This is the **single source of truth** for the `fjord` command line. [`SPEC.md`](../SPEC.md) §15 points here instead of repeating it. Any change to a command, flag, exit code or output shape MUST update this file in the same PR.

**Milestone** says when a command ships (see [`ROADMAP.md`](ROADMAP.md)). Commands marked *Later* are planned but not scheduled.

---

## 1. Conventions

* **Same actions as the apps.** Every app action ("Add a device", "Connect an app", "Recover") is the same `fjord-core` operation as a CLI command, using the same words.
* **Noun, then verb.** `fjord device approve`, `fjord backup run`. Everyday shortcuts are top-level: `capture`, `search`, `read`, `status`, `sync`.
* **Vault discovery.** Fjord searches upward from the current folder for `fjord.json`, like Git. Override with `--vault <path>` or the `FJORD_VAULT` environment variable.
* **Interactive by default.** Commands that need decisions ask plain-language questions. Every answer can also be given as a flag.
* **Plain zone names.** `raw`, `wiki` and `out` always mean the logical zones, whatever their folders are called.

### 1.1 Global Options
| Option | Meaning |
| :--- | :--- |
| `--vault <path>` | Use this vault instead of discovering one |
| `--json` | Machine-readable output (read-style commands) |
| `--yes` | Accept confirmations; never prompt |
| `-q`, `--quiet` | Print only errors |
| `-v`, `--verbose` | More detail (never prints note contents, tokens or keys) |
| `-h`, `--help` | Help for any command |
| `--version` | Print the Fjord version |

### 1.2 Environment
| Variable | Meaning |
| :--- | :--- |
| `FJORD_VAULT` | Same as `--vault` |
| `FJORD_LOCK_WAIT_MS` | How long a command waits for another Fjord process to finish, and a writing command then for another program to release Git's index lock (up to this long for each), before giving up with exit code 4 (default 10000) |

### 1.3 Writing to a Vault
* Only one Fjord process writes to a vault at a time. Writing commands hold an OS lock on `.fjord/lock`, which is released automatically when the process ends, so a crash never leaves the vault locked.
* `search`, `read` by id and `index rebuild` take the lock too, so the index is never built from half-written captures.
* Every writing command ends in exactly one Git commit containing only the files it wrote. Anything you have staged yourself is left staged and out of Fjord's commit.
* If the commit fails, the files the command wrote are removed, so the vault is left as it was.
* Fjord takes Git's own index lock only to write. Commands and MCP tools that only read (`status`, `doctor`, search, list, read) never take it, so they cannot make a commit, yours or Fjord's, fail with `index.lock` exists.
* When another program holds that lock (for example a `git commit` waiting in an editor), a write waits for it. If it is not released in time, the write fails with nothing kept. Fjord never removes the lock; if no Git program is running, one may have crashed, and you can remove `.git/index.lock` yourself. Locks on branches are not waited for.

### 1.4 Exit Codes
| Code | Meaning |
| :--- | :--- |
| 0 | Success |
| 1 | General error |
| 2 | Usage error (bad arguments) |
| 3 | Conflict (the page changed since it was read, several files have the id asked for, or a merge needs attention) |
| 4 | Vault busy: locked by another Fjord process, or Git's index locked by another program |
| 5 | Not found (also returned when access is not allowed) |
| 6 | Needs setup: something only a person can do is missing, such as a vault's first token, which is shown only in a terminal |

---

## 2. Command Index

| Command | Area | Milestone |
| :--- | :--- | :--- |
| [`fjord access log`](#fjord-access-log) | Apps & access | M5 |
| [`fjord app connect`](#fjord-app-connect) | Apps & access | M5 |
| [`fjord app list`](#fjord-app-list) | Apps & access | M5 |
| [`fjord app remove`](#fjord-app-remove) | Apps & access | M5 |
| [`fjord backup add`](#fjord-backup-add) | Backups | M6 |
| [`fjord backup list`](#fjord-backup-list) | Backups | M6 |
| [`fjord backup remove`](#fjord-backup-remove) | Backups | M6 |
| [`fjord backup restore`](#fjord-backup-restore) | Backups | M6 |
| [`fjord backup run`](#fjord-backup-run) | Backups | M6 |
| [`fjord backup verify`](#fjord-backup-verify) | Backups | M6 |
| [`fjord capture`](#fjord-capture) | Notes | M0 |
| [`fjord config`](#fjord-config) | Vault | M0 |
| [`fjord device approve`](#fjord-device-approve) | Devices | M2 |
| [`fjord device list`](#fjord-device-list) | Devices | M2 |
| [`fjord device remove`](#fjord-device-remove) | Devices | M2 |
| [`fjord digest`](#fjord-digest) | Curator | M4 |
| [`fjord doctor`](#fjord-doctor) | Vault | M0 (extended each milestone) |
| [`fjord forget`](#fjord-forget) | Notes | Later |
| [`fjord index rebuild`](#fjord-index-rebuild) | Notes | M1 |
| [`fjord init`](#fjord-init) | Vault | M0 |
| [`fjord join`](#fjord-join) | Devices | M2 |
| [`fjord key rotate`](#fjord-key-rotate) | Devices (advanced) | M2 |
| [`fjord log`](#fjord-log) | Vault | M0 |
| [`fjord privacy scan`](#fjord-privacy-scan) | Privacy | M3 |
| [`fjord privacy words`](#fjord-privacy-words) | Privacy | M3 |
| [`fjord read`](#fjord-read) | Notes | M1 |
| [`fjord review`](#fjord-review) | Curator | M4 |
| [`fjord search`](#fjord-search) | Notes | M1 |
| [`fjord serve`](#fjord-serve) | Server | M1 |
| [`fjord service`](#fjord-service) | Server | M1 |
| [`fjord status`](#fjord-status) | Vault | M0 |
| [`fjord sync`](#fjord-sync) | Devices | M2 |

---

## 3. Vault

### `fjord init`
```bash
fjord init [path] [--raw-dir <name>] [--out-dir <name>] [--encrypt] [--remote <git-url>]
```
Create a new vault: folders, `fjord.json`, `.gitignore`, `.fjordignore`, this device's ID, and the first commit. Asks for folder names, whether to encrypt, and (with encryption) shows the recovery kit and asks the user to confirm it. Spec: §6, §7.6.

* The target folder must not exist yet or be empty (a `.DS_Store` is fine). Fjord refuses an existing vault or Git repository.
* Folder names are validated before anything is written; an invalid name exits with code 2.
* The device name is this machine's hostname. The device ID is stored locally in `.fjord/device.json`.
* The first commit uses your Git identity; if none is configured, that one commit is authored as `Fjord <fjord@localhost>`.
* If anything fails, everything `fjord init` created is removed so it can be run again.

| Option | Meaning |
| :--- | :--- |
| `--raw-dir <name>` | Folder for the raw zone (default `raw`) |
| `--out-dir <name>` | Folder for the out zone (default `out`) |
| `--encrypt` | Turn on vault encryption (available from M2; until then it exits with an error) |
| `--remote <git-url>` | Record the Git remote as `origin`; nothing is pushed |

### `fjord status`
```bash
fjord status [--json]
```
Show counts per zone, uncommitted and unpushed changes, pending raw files, conflicts, and the last backup. Spec: §10.3.

```text
Vault    /Users/me/notes (main)
Device   MacBook-Pro (k7f3ab)
Zones    raw 3 files in stdin/ · wiki 1 file · out 0 files in stdout/
Changes  1 change not committed
Remote   origin (git@example.com:me/notes.git) · 1 commit not pushed
```

* Zone counts are files on disk, skipping dotfiles, raw sidecars and `.fjordignore` matches. A zone's folder is shown when it is not the default.
* `-v` lists the uncommitted paths. The remote line says `not pushed yet` when the branch has no upstream, and `up to date` when nothing is waiting.
* Pending raw files (M4), conflicts (M2) and the last backup (M6) are added when those features exist.

`--json` prints one object; fields are only ever added:

| Field | Meaning |
| :--- | :--- |
| `vault`, `vault_id`, `branch` | Vault folder, id, and current branch (`null` when detached) |
| `device` | `{device_id, name}` for this device (`name` is `null` if not in `fjord.json`) |
| `zones` | `{raw, wiki, out}`, each `{folder, files}` |
| `uncommitted`, `uncommitted_paths` | Number and list of uncommitted paths |
| `remote` | `{name, url, upstream}`, or `null` when no remote is set |
| `unpushed` | Commits not on the upstream, or `null` when there is no upstream yet |

### `fjord log`
```bash
fjord log [--limit <n>] [--json]
```
Show vault history with real commit messages (decrypted when encryption is on), newest first; `--limit` defaults to 20. Spec: §7.8.

```text
f76352b  2026-11-30 22:45  Fjord  fjord: capture 1 item
```

`--json` prints an array of `{commit, date, author, message}`: the full commit id, the author date in RFC 3339, the author name and the message's first line.

### `fjord config`
```bash
fjord config get <key>
fjord config set <key> <value>
```
Read or change `fjord.json` with schema validation. Keys use dot paths, e.g. `git.push_idle_seconds`. Spec: §6.3.

* Keys are dot paths; list items are numbered from 0, e.g. `backups.0.schedule_cron`.
* `get` shows the effective value, defaults included: text and numbers plainly, groups as JSON. A key with no value exits with code 5.
* `set` reads the value as text when the setting is text, and otherwise as JSON (`50`, `true`, `["cli"]`), falling back to text. `null` clears an optional setting; quote a literal word as `'"null"'`.
* Every change is checked against the whole manifest. An invalid value exits with code 2 and leaves `fjord.json` untouched. A value equal to the current one changes nothing.
* A valid change rewrites `fjord.json` in Fjord's own formatting and is saved as one commit, `fjord: set <key>`.
* Some keys are managed elsewhere and refused (exit 2): `version`, `vault_id`, `paths.*` (chosen at `fjord init`), `devices.*` (`fjord device`, M2) and `encryption.enabled` (M2).

### `fjord doctor`
```bash
fjord doctor [--json]
```
Check Git, Git filters, keychain access, the index, the remote and backups, and say in plain words what to fix. Spec: §5.

```text
✓ git          git version 2.50.1
✓ manifest     fjord.json is valid
✗ local-state  .gitignore does not exclude .fjord/, so local state could be committed
               Fix: Add a line `.fjord/` to .gitignore in the vault and commit it
! zones        missing zone folder(s): wiki/
               Fix: Create them in the vault with: mkdir wiki
1 problem(s) to fix, 1 warning(s).
```

* Checks today: `git` (installed), `vault` (found), `manifest` (`fjord.json` valid), `repository` (a Git repository), `local-state` (`.fjord/` exists and is ignored by Git), `zones` (folders exist), `device` (this device's ID is valid and listed), `lock` (no other writer), `identity` (Git name and email) and `labels` (no file is hidden by a label that cannot be read). Later milestones add Git filters, keychain, index, remote and backup checks.
* `labels` warns about files that count as `secret`, and so are not searched, only because their label cannot be read: a broken raw sidecar, broken frontmatter that may say `secret`, another spelling of the `sensitivity` key, or UTF-16 Markdown (`SPEC.md` §6.4, §6.5). Files labelled `secret` in a readable way are not listed. It names the first 10 paths (all of them with `--verbose`), each with its reason, and prints nothing read from inside a file. It reads the working tree and neither builds nor changes the index.
* Each check is `✓` ok, `!` a warning or `✗` a problem, and every warning or problem comes with a fix. Checks that depend on a failed one are skipped.
* Exits 1 if any check fails; warnings alone exit 0. `-q` shows only warnings and problems.
* `--json` prints `{ok, checks: [{check, status, message, fix}]}` with `status` one of `ok`, `warn`, `fail`; checks may be added later.

---

## 4. Notes

### `fjord capture`
```bash
fjord capture <file|->... [--text <note>] [--client <name>] [--sensitivity <level>] [--tag <tag>]...
```
Add one or more files (or standard input with `-`, or a quick note with `--text`) to `<raw>/<client>/`. Raw files are write-once. Spec: §6.4.

* Each capture is stored as `<YYYYMMDDTHHMMSSZ>-<device_id>[-<slug>].<ext>` with a `.meta.json` sidecar. The slug comes from the original file name; `--text` notes are `.md`, standard input is `.txt` (or `.bin` if it is not text).
* The capture is saved as one commit, `fjord: capture <n> item(s)`.
* Names are claimed without ever overwriting: if a name is taken (e.g. two captures in the same second), `-2`, `-3`, … is added.
* Every input is checked first (it exists, is a file, fits `raw.max_file_mb`, valid flags); if one fails, nothing is written. Files matching `.fjordignore` are skipped with a note.
* The sidecar records the sensitivity: `--sensitivity`, or `encryption.capture_default_sensitivity` when not given.

| Option | Meaning |
| :--- | :--- |
| `--text <note>` | Capture a short text note (alone or with files) |
| `--client <name>` | Raw subfolder (default `cli`) |
| `--sensitivity <level>` | `public`, `internal`, `private` or `secret` (default from `encryption.capture_default_sensitivity`) |
| `--tag <tag>` | Add a tag; repeatable |

A raw folder that is reached through a symlink is refused, so a capture never leaves the vault.

### `fjord search`
```bash
fjord search <query> [--zone raw|wiki|out]... [--tag <tag>]... [--type <type>] [--since <date>] [--until <date>] [--limit <n>] [--cursor <cursor>] [--json]
```
Search the vault. Keyword search in M1; semantic and graph search added in M3. Spec: §9.3.

* This runs the `fjord_search` tool (see `fjord serve`) with full access, so the same query gives the same results as an agent gets: every word must match, the last also as a prefix, and secret notes are not searched.
* Each hit prints its path and title, then an excerpt with matches in `[` `]`. With none it prints `No matches.` and exits 0.
* When more hits remain, the last line gives the `--cursor` value for the next ones.
* `--json` prints the tool's result: `{items: [{path, zone, title, snippet, score}], next_cursor?}`.

| Option | Meaning |
| :--- | :--- |
| `--zone <zone>` | `raw`, `wiki` or `out`; repeatable (default all) |
| `--tag <tag>` | Only notes with this tag; repeatable, all must match |
| `--type <type>` | Only pages of this frontmatter type |
| `--since <date>`, `--until <date>` | A day (`2026-11-30`, UTC, inclusive) or an RFC 3339 time; undated notes are left out |
| `--limit <n>` | Most hits (default 20, at most 100) |
| `--cursor <cursor>` | Continue after an earlier search's `next_cursor` |

### `fjord read`
```bash
fjord read <path|id> [--json [--cursor <cursor>]]
```
Print a note. Spec: §6.4.

* The argument is an id if it is a ULID, and otherwise a path from the vault's root, as search shows it. This runs the `fjord_read` tool with full access: it opens only the files search and list show, `secret` notes included.
* Prints the whole file: byte for byte when piped or redirected. On a terminal, carriage returns are removed and other control characters, except line breaks and tabs, show as `�`, so a captured file cannot drive the terminal.
* For a file whose text cannot be read yet (anything but UTF-8 Markdown, plain text and JSON, until extraction arrives in M3) it prints the file's metadata instead.
* `--json` prints the tool's result: metadata and one part of at most 64 KB, with a `next_cursor` to pass as `--cursor` while more remains.
* Exits 5 when there is no such note, 3 when several files have the id, and 4 when reading by id and another writer keeps the vault busy.

### `fjord index rebuild`
```bash
fjord index rebuild [--json]
```
Read every file again into the search index, e.g. after corruption. Spec: §9.1.

* The vault lock is held throughout: searches and writing commands wait until it finishes, up to `FJORD_LOCK_WAIT_MS`, then report busy. A search sees the old index or the new one, never a partial one.
* A damaged index database is deleted and made anew. A rebuild that fails for another reason keeps the old index.
* Prints how many files are listed and how many are searchable; `--json` prints `{"files": …, "searchable": …}`.
* Rebuilding for a new embedding model in the background, while keyword search stays available, comes with M3 (`SPEC.md` §9.4).

### `fjord forget`
*Later.*
```bash
fjord forget <path>
```
Remove a file from all history: rewrite, force-push and purge the index. Warns that existing backups keep it until they expire. Spec: §10.5.

---

## 5. Server

### `fjord serve`
```bash
fjord serve [--stdio | --http [<addr>]] [--expose] [--allow-host <name>]...
```
Start the MCP server. `--stdio` runs with the `owner` preset. `--http` serves Streamable HTTP, on `127.0.0.1:8742` unless another address is given, to clients holding the vault's token. Spec: §8.5, §13.

| Option | Meaning |
| :--- | :--- |
| `--stdio` | Serve over standard input/output (default) |
| `--http [<addr>]` | Serve Streamable HTTP on an IP address and port; port `0` picks a free one. Names such as `localhost:8742` are not accepted |
| `--expose` | Let `--http` listen on an address other machines can reach |
| `--allow-host <name>` | Also answer requests that call this machine `<name>`, a host name or IP address without a port. May be repeated; needs `--http`, and not with `--expose` |

* Over stdio, standard output carries only MCP messages; errors before the server starts (e.g. not inside a vault) go to standard error with exit code 1. The server exits when the client closes its input.
* The client's preset comes only from the transport: stdio is always `owner`, and over HTTP the token decides. Tools never accept a preset or scope from the client.
* Tool failures are results with `isError: true` and `{"error": {"code", "message"}}`, where `code` is one of `not_found`, `conflict`, `too_large`, `rate_limited`, `invalid_argument` or `internal`. A tool the preset may not call reports `not_found`.
* List tools take `cursor` and `limit` (default 20, at most 100) and return `next_cursor` while more remain.
* Unknown or malformed arguments are `invalid_argument`. A tool that waits longer than `FJORD_LOCK_WAIT_MS` for another writer, or for another program to release Git's index lock, reports `conflict`; search and list wait for other writers too, because they update the index first.
* Paths are vault-relative, with the vault's folder names. `zones` take the logical names `raw`, `wiki` and `out`.

| Tool | Arguments (`*` required) | Result |
| :--- | :--- | :--- |
| `fjord_search` | `query`*, `zones`, `tags`, `type`, `since`, `until`, `limit`, `cursor` | `{items: [{path, zone, title, snippet, score}], next_cursor?}` |
| `fjord_list` | `zones`, `folder`, `tags`, `limit`, `cursor` | `{items: [{path, zone, title, id?, type?, tags, date?, sensitivity, size}], next_cursor?}`, ordered by path |
| `fjord_read` | `path` or `id`, `cursor` | `{path, zone, hash, size, title, id?, type?, tags, sensitivity, date?, source?, content, next_cursor?}` |
| `fjord_capture` | `text` or `content_base64`, `file_name`, `sensitivity`, `tags` | `{path, id}`; stored in `<raw>/mcp/` |
| `fjord_wiki_write` | `path`*, `content`*, `base_hash` | `{path, id, hash, created}` |
| `fjord_status` | none | The `fjord status --json` object; only `zones` for limited presets |

* `since` and `until` take a day (`2026-11-30`, UTC, inclusive) or an RFC 3339 time.
* `fjord_read` sends the text of Markdown, plain text and JSON files in parts of at most 64 KB (`content` is `null` for other files). Search words must all match, and secret notes are not searched.
* A page whose frontmatter cannot be read, or that spells the key differently (`Sensitivity:`), is listed as `secret`, and not searched, when it may be labelled so; writing over the latter is refused (`SPEC.md` §6.5).
* A raw file whose `.meta.json` sidecar cannot be read (broken, not a plain file, or with an unknown field or level) is listed as `secret` and not searched. A raw file without a sidecar is unlabelled (`private`).
* `fjord_wiki_write` creates a page, or replaces it when `base_hash` is the `hash` from `fjord_read`; otherwise it reports `conflict`. Pages are at most 1 MB. Fjord assigns the page's `id` (leave it out, or send back the page's own), keeps `created` (a page without one takes the one sent) and, when left out, `sensitivity`; content without frontmatter keeps the page's own. A page that is not UTF-8, or whose frontmatter cannot be read, is refused (`invalid_argument`) until fixed by hand. Each write is one commit (`fjord: create wiki page` or `fjord: update wiki page`), preceded by `fjord: save wiki page before update` when the page held an uncommitted edit.
* `fjord_capture` follows `raw.max_file_mb` (`too_large`) and `.fjordignore`.

To use it from an MCP client such as Claude Code, register the command `fjord --vault /path/to/vault serve --stdio`. [`clients.md`](clients.md) gives the steps for Claude Code and Open WebUI.

**Over HTTP**
* Clients connect to `http://<addr>/mcp` and send `Authorization: Bearer <token>`; a token in the address does not count. The server prints `Listening on <url>` to standard error.
* The first start makes the vault's token and shows it once, only when standard error is a terminal; otherwise it exits 6 and says to run it in one. `.fjord/tokens.json` holds only the token's SHA-256. The token gives the `owner` preset, which is full access. Delete the file to revoke it, at once even while the server runs, then start the server in a terminal to make a new one.
* On a loopback address, a client must call the server `127.0.0.1`, `localhost`, `[::1]`, the address given or a name added with `--allow-host`; any other `Host` gets 403. A request with an `Origin` header gets 403, so web pages cannot call the server.
* `--allow-host` opens nothing to other machines; it only widens the names accepted, and the token and the `Origin` check still apply. Add only names you control or that resolve only on this machine. For a client in a container on Docker Desktop for macOS, which forwards `host.docker.internal` to the loopback address, run `fjord serve --http --allow-host host.docker.internal` and point the client at `http://host.docker.internal:8742/mcp`. Linux has not been tried: there that name usually leads to Docker's bridge address, where a loopback server does not listen.
* There are no sessions: no `Mcp-Session-Id`, and `GET` and `DELETE` get 405. A missing or wrong token gets 401, and any path but `/mcp` 404. A request may be as large as a capture of `raw.max_file_mb` in base64 (the setting is read at start).
* `--expose` permits an address other machines can reach and drops the `Host` check. The connection is not encrypted, and the server warns of it: put a TLS reverse proxy, Tailscale or WireGuard in front. OAuth for remote apps comes in M5.
* Ctrl-C and `SIGTERM` stop the server: it takes no new connections, says that it is stopping (not with `-q`) and answers the requests in progress before it exits. With none in progress it exits at once. Otherwise it allows as long as a write can take: four times `FJORD_LOCK_WAIT_MS` plus 30 s (70 s by default). A request still running then gets no reply, though a write in progress is still finished. A second Ctrl-C does not hurry it.
* Exits 2 for bad flags, or a non-loopback address without `--expose`; 6 when there is no token yet and no terminal to show a new one on; 1 when the address is in use or the token file cannot be used.

With the server running, register it in Claude Code with:

```bash
claude mcp add --transport http fjord http://127.0.0.1:8742/mcp --header "Authorization: Bearer <token>"
```

### `fjord service`
```bash
fjord service install [--http [<addr>]]
fjord service uninstall
fjord service status
```
Run Fjord in the background using launchd (macOS) or systemd user services (Linux): the server, and from later milestones scheduled sync, digest and backups. Spec: §1.4.

* The service runs `fjord --vault <root> serve --http <addr>` (`127.0.0.1:8742` unless `--http` gives another), starts at login, and restarts when the server crashes — but not when it stops well. It always stays on loopback: `install` has no `--expose`, and a non-loopback address or port `0` is a usage error.
* One vault has one service: the definition is named after the vault's location (`dev.fjord.server-<8 hex>.plist` in `~/Library/LaunchAgents`, `fjord-<8 hex>.service` in `~/.config/systemd/user`), so several vaults can each have one. `uninstall` and `status` find a vault's service the same way.
* `install` needs the vault's token to exist already, because a new token is shown only in a terminal: run `fjord serve --http` there once first. Installing again replaces the definition, so it picks up a new address or a new `fjord` program.
* The definition gives the server at least its stop wait (see `fjord serve`) before killing it, through launchd's `ExitTimeOut` or systemd's `TimeoutStopSec`, so a write is not cut off half-way. `FJORD_LOCK_WAIT_MS` at install is stored in the service's environment, so the server's wait and the timeout agree.
* The server's own messages go to `<vault>/.fjord/service.out.log` and `.err.log` (gitignored). They hold only the server's plain lines — never note bodies or tokens.
* `uninstall` stops the server and then removes the definition; logs stay. It is no error when there is none. If launchd or systemd will not stop the server, `uninstall` exits 1 and keeps the definition, so a server that still runs is never left without one: fix the cause and run it again. Installing over a running service waits for launchd to let go of the old server before it loads the new one. If the manager will not load a new definition, `install` exits 1 and puts the folder back as it was: the new definition is removed, or the earlier one restored, so nothing that never ran is left to be tried at every login.
* `uninstall` and `status` need no vault to open: when `--vault` names a folder that was moved or deleted, they still find its service by that path, spelled as `install` saw it (symlinks in the parent folders resolved). `install` does need the vault.
* `status` says whether the service is installed and running (`--json`: `manager`, `installed`, `running`, `state`, `definition`). Under launchd `running` is true only while the service's state is `running`: one that is loaded but waiting to restart after a crash is installed, not running, and `state` says what it is.
* Revoking the token (see `fjord serve`) while the service runs leaves it with no token at its next start, and a service has no terminal to show a new one on, so the server exits 6. systemd does not restart on 6 (`RestartPreventExitStatus=6`): `systemctl --user status` shows it failed until you make a new token in a terminal and run `fjord service install` again, which starts it. launchd cannot tell exit codes apart: it tries again every ten seconds, adding a line to `service.err.log` each time, and the server starts by itself once the new token exists.
* Only the launchd path has been tried against a real manager. The systemd unit is checked as rendered text and the Linux commands only through their code, not on a live system.
* Exits 2 for a bad `--http` address or port `0`; 6 when the vault has no token yet; 1 when launchd or systemd refuses.

---

## 6. Sync & Devices

### `fjord sync`
```bash
fjord sync
```
Pull (rebasing with the merge driver) and push now, instead of waiting for push-on-idle. Spec: §10.3.

### `fjord join`
```bash
fjord join <git-url> [path] [--recover]
```
Set up this device for an existing vault: clone, create device keys, and send a pairing request. Another device approves it with `fjord device approve`. With `--recover`, the recovery phrase approves instead. Spec: §7.5, §7.6.

### `fjord device approve`
```bash
fjord device approve
```
List pending pairing requests, show each matching code, and ask for the access level. Spec: §7.5.

### `fjord device list`
```bash
fjord device list [--json]
```
List devices with their access levels and last activity. Spec: §7.4.

### `fjord device remove`
```bash
fjord device remove <name>
```
Remove a device and rotate keys for future writes automatically. Spec: §7.7.

### `fjord key rotate`
*Advanced; hidden from the main help.*
```bash
fjord key rotate [--reencrypt]
```
Start a new key epoch. `--reencrypt` also re-encrypts current files. Spec: §7.7.

---

## 7. Curator

### `fjord digest`
```bash
fjord digest [--dry-run] [--provider <name>] [--watch]
```
Process new raw files into wiki pages on a `curator/<run>` review branch. `--dry-run` lists what would be processed. Spec: §11.

### `fjord review`
```bash
fjord review list
fjord review show <run>
fjord review accept <run>
fjord review reject <run>
```
Inspect and accept or reject a curator run. Spec: §8.4.

---

## 8. Apps & Access

### `fjord app connect`
```bash
fjord app connect <name> --preset <preset> [--expires <duration>]
```
Create a static token for an app (`assistant`, `reader`, `capture`, …). Shown once. Cloud connectors use OAuth through `fjord serve` instead. Spec: §8.2, §8.5.

### `fjord app list`
```bash
fjord app list [--json]
```
List connected apps, their presets, expiry and last use.

### `fjord app remove`
```bash
fjord app remove <name>
```
Revoke an app's token or OAuth grant immediately.

### `fjord access log`
```bash
fjord access log [--app <name>] [--since <time>] [--json]
```
Show which app called which tool and which paths were returned. No content. Spec: §8.5.

---

## 9. Privacy

### `fjord privacy scan`
```bash
fjord privacy scan [--zone raw|wiki|out] [--json]
```
Report detected personal data and secrets. Spec: §8.3.

### `fjord privacy words`
```bash
fjord privacy words add <word>
fjord privacy words list
fjord privacy words remove <word>
```
Manage the private word list used for redaction. Stored outside the vault. Spec: §8.3.

---

## 10. Backups

### `fjord backup add`
```bash
fjord backup add <name> folder <path> [--schedule <cron>] [--no-encrypt]
fjord backup add <name> rclone <remote> [--schedule <cron>] [--no-encrypt]
```
Add a backup target. `--no-encrypt` is refused when vault encryption is off. Spec: §14.

### `fjord backup run`
```bash
fjord backup run [<name>]
```
Back up now to one target, or all targets.

### `fjord backup list`
```bash
fjord backup list [--json]
```
List targets with last run and last verify results.

### `fjord backup verify`
```bash
fjord backup verify [<name>]
```
Download the latest backup, check its hash and test-decrypt it in memory.

### `fjord backup restore`
```bash
fjord backup restore <name> <path>
```
Restore a vault from a backup into an empty folder. Asks for the recovery phrase.

### `fjord backup remove`
```bash
fjord backup remove <name>
```
Remove a backup target from `fjord.json`. Does not delete existing backups.
