# Changelog

All notable changes to the `fjord` CLI and the crates published with it
(`fjord-core`, `fjord-git`, `fjord-index`, `fjord-mcp`, `fjord-cli`) are
recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and versions follow [Semantic Versioning](https://semver.org/).

Write entries under `## [Unreleased]` as changes land; `scripts/release.sh
prepare` turns them into the release's section, and the release workflow
reads that section at the tagged commit for the GitHub release notes.

## [Unreleased]

### Added

- A new Fjord, rebuilt from scratch: a local vault of plain Markdown under
  Git (`fjord init`, `capture`, `status`, `log`, `config`, `doctor`), a
  keyword index (`fjord search`, `fjord index rebuild`), and an MCP server
  over stdio and localhost HTTP that can run as a launchd or systemd service
  (`fjord serve`, `fjord service`).

### Changed

- **Breaking:** this release replaces the `fjord` from
  [sovereignfs/fjord](https://github.com/sovereignfs/fjord) (0.5.0 and
  earlier). The vault format and commands are new, and there is no upgrade
  path from 0.5.x repositories. The crates `fjord-core` and `fjord-cli`
  continue on crates.io from this version.
