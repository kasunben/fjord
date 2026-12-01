# Fjord — Connecting AI Clients

How to use a vault from Claude Code (over stdio) and from Open WebUI (over HTTP). The server's flags, tools and limits are in [`CLI.md`](CLI.md) §5 and [`SPEC.md`](../SPEC.md) §13.

## Before you connect

Both setups give the client the `owner` preset, which is full access to the vault (`SPEC.md` §13.4):

* The model can list and read every note the tools show, **including notes labelled `secret`** (search skips them, reading one by path does not). It can add captures and create or replace wiki pages.
* **Whatever a tool returns goes to the model.** With a cloud model, that text leaves your device. The client may also keep it, in session transcripts or chat history.
* A note can contain text that tries to instruct the model (`SPEC.md` §8.4). Check what a client writes: each write is a Git commit, so `fjord log` shows it.

Vaults are not encrypted yet (M2). Try a client on a new vault or a copy first.

## Install Fjord

From a checkout of this repository:

```bash
cargo install --path crates/fjord-cli --locked
```

This puts `fjord` in `~/.cargo/bin`. If you have no vault, create one with `fjord init <path>`.

## Claude Code (stdio)

Claude Code starts the server itself, so nothing needs to be running.

```bash
claude mcp add --scope user fjord -- "$HOME/.cargo/bin/fjord" --vault /path/to/vault serve --stdio
```

* `--scope user` makes the vault available in every folder. Without it, Claude Code uses it only in the folder where you ran the command.
* Give full paths: the server may be started from any folder.
* `claude mcp get fjord` shows whether it connects.
* In its default permission mode, Claude Code asks before it uses a tool. If you allow `fjord_capture` or `fjord_wiki_write` without asking, it can change the vault on its own.
* To remove it, run `claude mcp remove fjord`.

## Open WebUI (HTTP)

These steps are for Open WebUI in Docker Desktop on the same Mac as the vault. Open WebUI's server makes the calls, not your browser.

### 1. Start Fjord

In a terminal, and leave it running:

```bash
fjord --vault /path/to/vault serve --http --allow-host host.docker.internal
```

The first start creates the vault's token and shows it once: copy it. `--allow-host` lets the container call your Mac by that name, without opening anything to other machines ([`CLI.md`](CLI.md) §5).

### 2. Add the connection

As an Open WebUI administrator, open **Admin Panel → Settings → Integrations**, and next to **External Tool Servers** choose **+**.

| Field | Value |
| :--- | :--- |
| Type | **MCP Streamable HTTP**. The form starts as **OpenAPI**: click it to change it |
| Name | `Fjord` |
| Connection ID | `fjord` |
| URL | `http://host.docker.internal:8742/mcp` |
| Auth | **Bearer**, with the token |

The circular-arrows button beside the URL checks the connection and should report **Connection successful**. Then choose **Save** in the form, and **Save** at the bottom of the Integrations page.

* Leave **Access** on **Private**, which keeps the connection to administrators. Anyone who may use it can read and change the whole vault.
* Open WebUI stores the token, so whoever controls Open WebUI controls the vault. Deleting `.fjord/tokens.json` revokes it at once.

### 3. Use it in a chat

Choose a model that can call tools, open **+ → Tools** below the message box and switch **Fjord** on.

* The model sees the tools under the connection ID: `fjord_fjord_search`, `fjord_fjord_read`, `fjord_fjord_capture` and so on.
* Open WebUI's own tools, such as `search_notes` and `write_note`, work on Open WebUI's notes, not on your vault.

### If it does not connect

| Symptom | Check |
| :--- | :--- |
| **Connection failed** | Fjord is running; it was started with `--allow-host host.docker.internal`; the URL ends in `/mcp`; the token is the current one |
| The model does not use Fjord | The tool is switched on in that chat; the model can call tools; your user may use the connection |

## What has been tested

| Client | How | Result |
| :--- | :--- | :--- |
| Open WebUI 0.13.5 (slim image), Docker Desktop (engine 29.1.3), macOS | A scripted stand-in model asked for: search, read, capture, create a wiki page, read it, update it with `base_hash`, a stale write, search again and status | All passed on 2026-12-01: the stale write was refused with `conflict`, and each other write made one commit |
| Claude Code 2.1.212 with Claude Sonnet 5, macOS | A headless run (`claude -p`) over stdio asked for the same steps | All passed on 2026-12-01: the stale write was refused with `conflict`, and each other write made one commit |

Limits of the Claude Code test:

* `claude mcp add`, without `--scope`, and `claude mcp get` showed the server connected. The run itself loaded the same server command from an `--mcp-config` file.
* The six tools were allowed in advance, so no permission prompt was seen.
* Tool search was turned off (`ENABLE_TOOL_SEARCH=false`), so the tools were loaded up front.

Limits of the Open WebUI test:

* No real language model was used, so it shows that the two programs work together, not how well a model uses the tools.
* The connection was set up with Open WebUI's `TOOL_SERVER_CONNECTIONS` variable. The form above was checked on screen, including the connection check, but no connection was saved through it.
* Open WebUI spoke MCP `2026-07-28` and sent no `Origin` header.

Linux, and Open WebUI installed without Docker, have not been tried.
