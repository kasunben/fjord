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

## Repository Layout

```text
.
├── crates/                 # Rust workspace crates (core, cli, mcp, wasm)
├── docs/
│   ├── CLI.md              # Single reference for every fjord command
│   ├── ROADMAP.md          # Milestones, task IDs, and status
│   ├── epics/              # Per-milestone task blocks
│   ├── development-workflow.md  # Trunk model, branching, and inner-loop checks
│   └── ci.md               # Streamlined CI triggers and release gates
├── scripts/
│   └── check-skills-sync.sh     # Enforces parity between .agents/ and .claude/ skills
├── .agents/skills/         # Canonical agent workflow skills
├── .claude/skills/         # Mirrored agent workflow skills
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
- **Development Workflow:** [`docs/development-workflow.md`](docs/development-workflow.md)
- **CI & Release Policy:** [`docs/ci.md`](docs/ci.md)
- **Contribution Guide:** [`CONTRIBUTING.md`](CONTRIBUTING.md)
- **Agent Rules:** [`AGENTS.md`](AGENTS.md)

---

## License

This project is licensed under the **Mozilla Public License 2.0 (MPL-2.0)**. See [`LICENSE`](LICENSE) for full terms.