# Fjord

**Local-first, Git-versioned, privacy-gated personal knowledge fabric built in Rust.**

Fjord stores your personal knowledge base as plain, human-readable files in a local Git repository, compiles a fast embedded search and graph index, and exposes controlled context to AI agents over the Model Context Protocol (MCP)—enforcing explicit privacy gates before any data leaves your machine.

---

## Core Principles

- **Local-First & Plaintext-Native:** Notes, structured entities, and metadata live on disk in open formats you own—no proprietary cloud lock-in.
- **Git-Versioned History:** Every mutation is auditable, diffable, and reversible using standard Git semantics.
- **Privacy-Gated Agent Access:** Sensitivity tiers, scope-bounded capability tokens, and deterministic PII/secret redaction sit between your vault and any MCP client.
- **Portable Rust Core:** A shared Rust workspace (`fjord-core`) powers the CLI, local MCP server, and WebAssembly bindings.

---

## Overview

### System
Your own devices hold keys; capture apps hold only public keys and can add but never read; AI agents and apps hold tokens and see only what Fjord's access rules allow. The Git host and backups only ever receive ciphertext.

```mermaid
flowchart TB
    subgraph clients["Clients"]
        direction LR
        dev["<b>Your devices</b><br/>CLI, apps · hold keys"]
        cap["<b>Capture apps</b><br/>Public keys only"]
        ai["<b>AI agents and apps</b><br/>Tokens, no keys"]
    end

    fjord["<b>Fjord</b><br/>Core · MCP server · curator · access control"]
    vault[("<b>Vault (Git repository)</b><br/>raw · wiki · out · keys")]
    host["<b>Git host</b><br/>Ciphertext only"]
    backups["<b>Backups</b><br/>Encrypted git bundle"]

    dev --> fjord
    cap --> fjord
    ai --> fjord
    fjord --> vault
    vault --> host
    vault --> backups

    classDef client fill:#EEEDFE,stroke:#534AB7,color:#26215C
    classDef core fill:#E1F5EE,stroke:#0F6E56,color:#04342C
    classDef store fill:#F1EFE8,stroke:#5F5E5A,color:#2C2C2A
    class dev,cap,ai client
    class fjord core
    class vault,host,backups store
```

### Note flow
Anything captured lands in `raw` (write-once). An AI curator, local or cloud, turns raw sources into Markdown `wiki` pages, and deliverables built from the wiki go to `out`. Every step is a Git commit.

```mermaid
flowchart TB
    subgraph vault["Vault"]
        direction LR
        capture["<b>Capture</b><br/>Any file type"]
        rawz["<b>raw</b><br/>Write-once"]
        curator["<b>Curator</b><br/>Local or cloud AI"]
        wikiz["<b>wiki</b><br/>Markdown"]
        outz["<b>out</b><br/>Any format"]
        capture --> rawz --> curator --> wikiz --> outz
    end

    index["<b>Index and search</b><br/>You and your agents ask questions here"]
    vault -. searched through .-> index

    classDef zone fill:#EEEDFE,stroke:#534AB7,color:#26215C
    classDef engine fill:#E1F5EE,stroke:#0F6E56,color:#04342C
    classDef plain fill:#F1EFE8,stroke:#5F5E5A,color:#2C2C2A
    class rawz,wikiz,outz zone
    class curator,index engine
    class capture plain
```

### Crate layers
Each layer builds only on the layers below it; `fjord-wasm` uses only `fjord-core`. `fjord-core` is shared by the CLI, the server and the apps, so it stays pure Rust that also compiles to WebAssembly.

```mermaid
flowchart TB
    subgraph entry["Entry points"]
        direction LR
        cli["<b>fjord-cli</b><br/>The fjord command"]
        wasm["<b>fjord-wasm</b><br/>Web and mobile apps"]
        cli ~~~ wasm
    end

    subgraph services["Services"]
        direction LR
        mcp["<b>fjord-mcp</b><br/>MCP server"]
        curator["<b>fjord-curator</b><br/>AI digest"]
        git["<b>fjord-git</b><br/>Git and sync"]
        index["<b>fjord-index</b><br/>Search"]
        backup["<b>fjord-backup</b><br/>Backups"]
        mcp ~~~ curator ~~~ git ~~~ index ~~~ backup
    end

    core["<b>fjord-core</b><br/>Pure Rust, also runs in WebAssembly"]

    entry --> services --> core

    classDef entryStyle fill:#F1EFE8,stroke:#5F5E5A,color:#2C2C2A
    classDef serviceStyle fill:#E1F5EE,stroke:#0F6E56,color:#04342C
    classDef coreStyle fill:#FAECE7,stroke:#993C1D,color:#4A1B0C
    class cli,wasm entryStyle
    class mcp,curator,git,index,backup serviceStyle
    class core coreStyle
```

Diagram sources live in [`docs/diagrams/`](docs/diagrams/).

---

## Repository Layout

```text
.
├── crates/                 # Rust workspace crates (core, cli, mcp, wasm)
├── docs/
│   ├── CLI.md              # Single reference for every fjord command
│   ├── clients.md          # Setting up Claude Code and Open WebUI
│   ├── ROADMAP.md          # Milestones, task IDs, and status
│   ├── epics/              # Per-milestone task blocks
│   ├── diagrams/           # Mermaid overview diagrams
│   ├── development-workflow.md  # Trunk model, branching, and inner-loop checks
│   └── ci.md               # Streamlined CI triggers and release gates
├── scripts/
│   ├── check-skills-sync.sh     # Enforces parity between .agents/ and .claude/ skills
│   └── release.sh               # Cuts, tags and verifies a CLI release
├── .agents/skills/         # Canonical agent workflow skills
├── .claude/skills/         # Mirrored agent workflow skills
├── .github/workflows/      # ci.yml (release gate) and the generated fjord-cli-release.yml
├── dist-workspace.toml     # Release build config for dist (generates the release workflow)
├── deny.toml               # Dependency policy checked by cargo deny in CI
├── CHANGELOG.md            # Release notes, written under [Unreleased] as changes land
├── RELEASING.md            # How a release is cut, built and published
├── AGENTS.md               # Agent execution rules and security invariants
├── CLAUDE.md               # Claude Code repository entry instructions
├── CONTRIBUTING.md         # Branch naming, Conventional Commits v1.0.0, and PR rules
└── SPEC.md                 # System architecture, data model, and privacy invariants
```

---

## Development Workflow

Fjord uses a protected two-trunk Git workflow:

1. **`main`** — Protected production/release trunk. Receives merge commits exclusively from `develop` via reviewed PRs.
2. **`develop`** — Permanent active integration trunk. All feature, fix, docs, and chore branches fork from `develop`.
3. **Working Branches** — Named `<type>/<short-kebab-slug>` (e.g., `feat/m0-t01-cargo-workspace`, `fix/mcp-redaction-bypass`) using [Conventional Commits v1.0.0](https://www.conventionalcommits.org/en/v1.0.0/).

### Quick Start

```bash
# Clone and switch to the active integration branch
git clone https://github.com/<your-username>/fjord.git
cd fjord
git checkout develop

# Verify agent skill mirrors stay synchronized
bash scripts/check-skills-sync.sh
```

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for commit/branch conventions and [`docs/development-workflow.md`](docs/development-workflow.md) for the full task lifecycle.

---

## Documentation

- **Architecture & Specification:** [`SPEC.md`](SPEC.md)
- **CLI Reference:** [`docs/CLI.md`](docs/CLI.md)
- **Connecting AI Clients:** [`docs/clients.md`](docs/clients.md)
- **Roadmap:** [`docs/ROADMAP.md`](docs/ROADMAP.md)
- **Diagrams:** [`docs/diagrams/`](docs/diagrams/)
- **Development Workflow:** [`docs/development-workflow.md`](docs/development-workflow.md)
- **CI & Release Policy:** [`docs/ci.md`](docs/ci.md)
- **Releasing:** [`RELEASING.md`](RELEASING.md)
- **Contribution Guide:** [`CONTRIBUTING.md`](CONTRIBUTING.md)
- **Agent Rules:** [`AGENTS.md`](AGENTS.md)

---

## License

This project is licensed under the **Mozilla Public License 2.0 (MPL-2.0)**. See [`LICENSE`](LICENSE) for full terms.