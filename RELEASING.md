# Releasing

How a release of the `fjord` CLI is cut, built and published. CI's trigger
rules are in [`docs/ci.md`](docs/ci.md); branch and PR rules are in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## What a release is

| Thing | Where | Made by |
| --- | --- | --- |
| Tag `fjord-cli-vX.Y.Z` | this repository, on `main` | `scripts/release.sh tag` |
| Binaries for macOS (arm64, x86_64) and Linux (arm64, x86_64, static musl), a shell installer, checksums | the GitHub release for that tag | [`dist`](https://github.com/axodotdev/cargo-dist), from `.github/workflows/fjord-cli-release.yml` |
| Homebrew formula `fjord` | [`kasunben/homebrew-tap`](https://github.com/kasunben/homebrew-tap) (`brew install kasunben/tap/fjord`) | the same workflow's `publish-homebrew-formula` job |
| Crates `fjord-core`, `fjord-git`, `fjord-index`, `fjord-mcp`, `fjord-cli` | [crates.io](https://crates.io/crates/fjord-cli) (`cargo install fjord-cli`) | a person, by hand, last |
| Schema tag `vX.Y.Z` (the SPEC version) | this repository | `scripts/release.sh tag`, only when missing |

Notes are written as changes land, under `## [Unreleased]` in
[`CHANGELOG.md`](CHANGELOG.md). Versions follow [SemVer](https://semver.org/);
while the major is `0`, a minor release may break, and says so in the
changelog.

## Cutting a release

```bash
scripts/release.sh check   0.6.0             # read-only preflight, anywhere
scripts/release.sh prepare 0.6.0             # on develop
scripts/release.sh tag     0.6.0 --dry-run   # on main, after the promotion merge
scripts/release.sh tag     0.6.0
scripts/release.sh verify  0.6.0             # any time afterwards
```

1. **`prepare`** (on an up-to-date, clean `develop`) cuts
   `chore/release-X.Y.Z`, bumps `workspace.package.version` and the version
   each internal crate is named by, updates `Cargo.lock`, turns
   `[Unreleased]` into `## [X.Y.Z] - <date>`, runs fmt, clippy, the tests and
   `cargo publish --dry-run`, and makes one commit,
   `chore(release): fjord-cli X.Y.Z`. It never pushes, and puts `develop`
   back if anything fails.
2. Open that branch as a **draft PR into `develop`** (`/fj-create-pr`) and
   merge it as usual.
3. Open the **`develop` → `main` promotion PR**. Mark it ready, without
   `skip-ci`, so full CI runs; merge it with a **merge commit**.
4. **`tag`** (on `main` after `git pull`) checks that `main` is at X.Y.Z
   with a changelog section, that the tap and its token are in place, and
   that **CI passed on that exact merge commit** (it waits if CI is still
   running). Then it pushes the tag, watches the release workflow, retitles
   the release `fjord-cli X.Y.Z` (dist would title it from the changelog
   heading, date included) and runs `verify`.
5. **Publish the crates** (below).

The tag is pushed only after CI has vouched for the merge commit, which is
why CI also runs on pushes to `main` and why tagging is its own step rather
than part of the merge.

### If the release workflow fails

If it fails **before** a GitHub release exists, nothing is public: delete the
tag (`git push origin :refs/tags/fjord-cli-vX.Y.Z`; `git tag -d …`), fix
`main` through the normal flow, and tag again. Once a release exists, never
move or reuse the tag; cut the next patch version instead.

If only `publish-homebrew-formula` fails (usually the token), fix the token
and **re-run that job** from the Actions page. Do not re-tag.

## Tags

* `fjord-cli-vX.Y.Z`: CLI releases. The release workflow wakes only for
  tags in this namespace (`tag-namespace` in `dist-workspace.toml`), so a
  later component (the WASM package, M7) can tag `fjord-wasm-vX.Y.Z` without
  starting it. Only CLI releases are marked *Latest*, because installers and
  the README point at `releases/latest`.
* `vX.Y.Z`: the **SPEC / schema version**, not a software release. See below.

### Schema tag

Every vault's `fjord.json` carries a `$schema` URL pinned to a tag,
`fjord_core::manifest::SCHEMA_URL`
(`…/kasunben/fjord/v0.1.0/schemas/fjord-v1.json`). That URL only resolves if
the tag exists. `tag` therefore creates the schema tag at the release commit
when it is missing, and refuses to release when the schema file has changed
since the tag: a changed schema needs a new SPEC version, a new `SCHEMA_URL`
and a new tag, never a moved one. `verify` checks the tag exists and matches.

## Release builds (`dist`)

`.github/workflows/fjord-cli-release.yml` is **generated** from
[`dist-workspace.toml`](dist-workspace.toml) by `dist generate`, and its
`plan` job fails if the file differs from what dist would write. Never edit
it by hand: change `dist-workspace.toml`, run `dist generate`, commit both.
Its actions are updated by upgrading `dist` (`cargo-dist-version`), not by
Dependabot or by hand.

Choices made there, each explained in the file: macOS and Linux only
(Windows is later, per SPEC), Linux as static musl, named runners (the Arm
Linux build is native because SQLite is bundled C), no runs on pull
requests (`pr-run-mode = "skip"`, per `docs/ci.md`), and the Homebrew tap.

`ci.yml`'s `musl` job builds the same Linux targets on the same runners, so a
static-linking problem shows up in the promotion PR, not on release day.

## Homebrew

The formula is published to `kasunben/homebrew-tap` on every release. The
job authenticates with the repository secret **`HOMEBREW_TAP_TOKEN`**: a
fine-grained personal access token limited to `kasunben/homebrew-tap` with
*Contents: read and write*. Only the owner can make it:

```bash
gh secret set HOMEBREW_TAP_TOKEN --repo kasunben/fjord
```

A missing or wrong token fails quietly from a user's point of view: the
release is published first and the formula after, so the tap goes stale.
`tag` checks the secret and the tap exist before tagging; `verify` reads
`Formula/fjord.rb` back and checks its version and a `sha256` per archive.
Tokens expire: renew it before it does, or the next release's formula job
fails.

Homebrew keeps one version per formula; each release replaces the last.

### Moving users from the old tap

Earlier releases were in `sovereignfs/homebrew-tap`. After the first release
here has put `Formula/fjord.rb` in the new tap, add `tap_migrations.json` to
the **old** tap so `brew update` moves existing installs:

```json
{ "fjord": "kasunben/tap" }
```

Not before: a migration that points at a tap with no formula breaks
`brew upgrade` for everyone on the old one.

## Publishing to crates.io

Published by a person, after `verify` passes, because it needs the owner's
crates.io token (never stored in the repository or a workflow) and cannot be
undone: a version can be yanked, never replaced or deleted.

```bash
git switch --detach fjord-cli-vX.Y.Z      # publish exactly the tagged commit
cargo publish --workspace --dry-run --locked
cargo publish --workspace --locked        # in dependency order, waiting for each
git switch main
scripts/release.sh verify X.Y.Z           # now also reports the crates as published
```

* **Five crates ship together**: `fjord-cli` depends on `fjord-core`,
  `fjord-git`, `fjord-index` and `fjord-mcp`, and `cargo publish` needs every
  dependency on crates.io. `fjord-curator`, `fjord-backup` and `fjord-wasm`
  are `publish = false` until they hold real code; a name is claimed when
  there is something to publish under it, never ahead of time.
* **Versions continue from the old project.** `fjord-core` and `fjord-cli`
  were published at 0.4.0 from sovereignfs/fjord, and its GitHub releases
  reached 0.5.0. This codebase starts at **0.6.0**; `release.sh` refuses
  anything at or below 0.5.0. Old versions are **not** yanked: that would
  break lockfiles that use them.
* The bare name `fjord` on crates.io belongs to an unrelated project. The
  package is `fjord-cli`, the command is `fjord`, and the install command is
  `cargo install fjord-cli`.
* The first publish of a new name makes the publisher its owner; check with
  `cargo owner --list <crate>`.
* CI's `package` job runs `cargo publish --workspace --dry-run` and
  `cargo doc` with `-D warnings` on every promotion, so the crates stay
  publishable between releases.

Trusted Publishing (crates.io via GitHub OIDC, with no stored token) can
replace the manual step once the flow has run end to end a few times.

## Moving from sovereignfs/fjord

Once the first release here is verified and the crates are published:

1. Add the Homebrew `tap_migrations.json` (above).
2. Point the old repository's README at this one, then archive it. Archiving
   keeps its releases and installers downloadable.
3. Leave the old crates.io versions as they are; their newest metadata
   already comes from this repository once 0.6.0 is published.
