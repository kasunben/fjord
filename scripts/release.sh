#!/usr/bin/env bash
# Cut a release of the `fjord` CLI. RELEASING.md is the guide; in short:
#
#   scripts/release.sh check   X.Y.Z            # read-only preflight
#   scripts/release.sh prepare X.Y.Z            # on develop: release branch, bump, gates, one commit
#   scripts/release.sh tag     X.Y.Z [--dry-run] # on main after the promotion merge: CI check, tag, watch
#   scripts/release.sh verify  X.Y.Z            # check the published release, tap and crates.io
#
# Publishing the crates to crates.io stays a person's step (RELEASING.md):
# it needs the owner's token and cannot be undone.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

PACKAGE="fjord-cli"
TAG_PREFIX="fjord-cli-v"
CHANGELOG="CHANGELOG.md"
# The crates published together, in dependency order.
CRATES=(fjord-core fjord-git fjord-index fjord-mcp fjord-cli)
# The archives dist uploads; verify checks each one is on the release.
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl)

die() { printf 'release: %s\n' "$*" >&2; exit 1; }
say() { printf '==> %s\n' "$*"; }
warn() { printf 'release: warning: %s\n' "$*" >&2; }

usage() { sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }

[ $# -ge 2 ] || usage
CMD="$1"
VERSION="$2"
DRY_RUN=no
[ "${3:-}" = "--dry-run" ] && DRY_RUN=yes

[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "version must be X.Y.Z, got '$VERSION'"
TAG="${TAG_PREFIX}${VERSION}"

repo() { gh repo view --json nameWithOwner --jq .nameWithOwner; }
tap() { sed -n 's/^tap = "\(.*\)"$/\1/p' dist-workspace.toml; }
current_version() { sed -n '/^\[workspace.package\]/,/^\[/ s/^version = "\(.*\)"$/\1/p' Cargo.toml; }

# Succeeds if $1 sorts strictly after $2 as a semantic version.
version_gt() {
  [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)" = "$1" ]
}

require_clean() {
  if ! git diff --quiet || ! git diff --cached --quiet; then
    die "the working tree has changes; commit or stash them first"
  fi
}

require_branch() {
  local want="$1"
  [ "$(git branch --show-current)" = "$want" ] || die "run this on '$want'"
  git fetch --quiet origin "$want" --tags
  [ "$(git rev-parse HEAD)" = "$(git rev-parse "origin/$want")" ] ||
    die "'$want' is not the same as origin/$want; pull (or push) first"
}

require_tag_free() {
  git rev-parse -q --verify "refs/tags/$TAG" >/dev/null && die "tag $TAG already exists locally"
  [ -z "$(git ls-remote --tags origin "refs/tags/$TAG")" ] || die "tag $TAG already exists on origin"
}

unreleased_notes() {
  # The lines between `## [Unreleased]` and the next `## ` heading.
  awk '/^## \[Unreleased\]/ {on=1; next} /^## / {on=0} on' "$CHANGELOG" | grep -v '^[[:space:]]*$' || true
}

has_version_section() { grep -q "^## \[$VERSION\] - " "$CHANGELOG"; }

# Every vault's fjord.json names its schema by a URL pinned to a tag
# (fjord_core::manifest::SCHEMA_URL, e.g. .../fjord/v0.1.0/schemas/fjord-v1.json).
# That tag is the SPEC version, separate from the CLI's tags, and it must
# exist with the same schema the release writes, or the URL is dead.
schema_url() { tr -d '\n ' <crates/fjord-core/src/manifest.rs | sed -n 's/.*SCHEMA_URL:&str="\([^"]*\)".*/\1/p'; }
schema_tag() { schema_url | sed -n 's#.*/fjord/\([^/]*\)/schemas/.*#\1#p'; }
schema_path() { schema_url | sed -n 's#.*/fjord/[^/]*/\(schemas/.*\)$#\1#p'; }

# Prints "missing", "same" or "differs" for the schema tag against $1.
schema_tag_state() {
  local stag="$1" at="$2" path
  path="$(schema_path)"
  if [ -z "$(git ls-remote --tags origin "refs/tags/$stag")" ]; then echo missing; return; fi
  git fetch --quiet origin "refs/tags/$stag:refs/tags/$stag" 2>/dev/null || true
  if git diff --quiet "$stag" "$at" -- "$path"; then echo same; else echo differs; fi
}

# Never released here: the first crates.io version that is free is past the
# old sovereignfs/fjord releases (0.4.0 on crates.io, 0.5.0 on GitHub).
FLOOR="0.5.0"

cmd_check() {
  local cur
  cur="$(current_version)"
  say "$PACKAGE: workspace is at $cur, releasing $VERSION as $TAG"
  version_gt "$VERSION" "$cur" || die "$VERSION is not newer than $cur"
  version_gt "$VERSION" "$FLOOR" || die "$VERSION must be newer than $FLOOR (versions are never reused)"
  require_tag_free
  [ -n "$(unreleased_notes)" ] || die "$CHANGELOG has nothing under '## [Unreleased]'"
  say "preflight passed"
}

prepare_rollback() {
  [ "${PREPARE_DONE:-yes}" = yes ] && return
  warn "prepare failed; restoring develop"
  git reset --quiet --hard
  git switch --quiet develop
  git branch --quiet -D "$PREPARE_BRANCH"
}

cmd_prepare() {
  require_clean
  require_branch develop
  cmd_check
  local cur branch today
  cur="$(current_version)"
  branch="chore/release-$VERSION"
  today="$(date -u +%Y-%m-%d)"
  git rev-parse -q --verify "refs/heads/$branch" >/dev/null && die "branch $branch already exists"

  say "cutting $branch from develop"
  git switch --quiet -c "$branch"
  # Put everything back if anything below fails, `die` included (an ERR
  # trap would miss an explicit exit).
  PREPARE_BRANCH="$branch"
  PREPARE_DONE=no
  trap prepare_rollback EXIT

  say "bumping $cur -> $VERSION"
  # workspace.package.version, and the version each internal crate is named by.
  sed -i.bak \
    -e "/^\[workspace.package\]/,/^\[/ s/^version = \"$cur\"$/version = \"$VERSION\"/" \
    -e "/^fjord-[a-z]* = { path = /s/version = \"$cur\"/version = \"$VERSION\"/" \
    Cargo.toml
  rm -f Cargo.toml.bak
  [ "$(current_version)" = "$VERSION" ] || die "could not bump workspace.package.version"
  cargo update --workspace --quiet

  say "promoting [Unreleased] in $CHANGELOG"
  sed -i.bak "s/^## \[Unreleased\]$/## [Unreleased]\\
\\
## [$VERSION] - $today/" "$CHANGELOG"
  rm -f "$CHANGELOG.bak"

  say "running the gates (fmt, clippy, tests, package)"
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  cargo test --workspace --locked
  cargo publish --workspace --dry-run --locked --allow-dirty

  git add Cargo.toml Cargo.lock "$CHANGELOG"
  git commit --quiet -m "chore(release): $PACKAGE $VERSION"
  PREPARE_DONE=yes
  say "done: one commit on $branch. Read it with 'git show --stat HEAD', then:"
  say "  1. open a draft PR into develop (/fj-create-pr) and merge it"
  say "  2. open the develop -> main promotion PR, mark it ready, let CI pass, merge with a merge commit"
  say "  3. on main: scripts/release.sh tag $VERSION"
}

ci_conclusion() {
  gh run list --workflow ci.yml --commit "$1" --event push --limit 1 \
    --json databaseId,status,conclusion --jq '.[0] // empty | "\(.databaseId) \(.status) \(.conclusion)"'
}

cmd_tag() {
  require_clean
  require_branch main
  local sha r tap_repo
  sha="$(git rev-parse HEAD)"
  r="$(repo)"
  tap_repo="$(tap)"

  [ "$(current_version)" = "$VERSION" ] || die "main is at $(current_version), not $VERSION; merge the release first"
  has_version_section || die "$CHANGELOG has no '## [$VERSION] - <date>' section on main"
  require_tag_free

  say "checking the Homebrew tap and its token"
  gh repo view "$tap_repo" --json name >/dev/null 2>&1 || die "tap repository $tap_repo is missing or unreadable"
  gh secret list --repo "$r" --json name --jq '.[].name' | grep -qx HOMEBREW_TAP_TOKEN ||
    die "repository secret HOMEBREW_TAP_TOKEN is not set on $r (RELEASING.md § Homebrew)"

  local stag sstate
  stag="$(schema_tag)"
  [ -n "$stag" ] || die "could not read the schema tag from SCHEMA_URL"
  [ -f "$(schema_path)" ] || die "$(schema_path), named by SCHEMA_URL, does not exist"
  sstate="$(schema_tag_state "$stag" "$sha")"
  case "$sstate" in
    same) say "schema tag $stag exists and matches $(schema_path)" ;;
    missing) say "schema tag $stag is missing; it will be created at ${sha:0:9} with the release tag" ;;
    differs) die "$(schema_path) changed since $stag: bump the SPEC version and SCHEMA_URL first (RELEASING.md § Schema tag)" ;;
  esac

  say "waiting for CI on ${sha:0:9}"
  local run id status conclusion
  run="$(ci_conclusion "$sha")"
  [ -n "$run" ] || die "no CI run for ${sha:0:9} on main; was the promotion merged with [skip ci]?"
  read -r id status conclusion <<<"$run"
  if [ "$status" != "completed" ]; then
    gh run watch "$id" --exit-status >/dev/null || true
    read -r id status conclusion <<<"$(ci_conclusion "$sha")"
  fi
  [ "$conclusion" = "success" ] || die "CI on ${sha:0:9} is '$conclusion' (run $id); fix main before tagging"
  say "CI passed (run $id)"

  if [ "$DRY_RUN" = yes ]; then
    say "dry run: would tag $TAG at ${sha:0:9}, push it, and watch the release workflow"
    [ "$sstate" = missing ] && say "dry run: would also tag and push $stag"
    return
  fi

  if [ "$sstate" = missing ]; then
    git tag -a "$stag" -m "Fjord spec $stag (schemas)" "$sha"
    git push --quiet origin "refs/tags/$stag"
    say "pushed schema tag $stag"
  fi
  git tag -a "$TAG" -m "$PACKAGE $VERSION" "$sha"
  git push --quiet origin "refs/tags/$TAG"
  say "pushed $TAG; waiting for the release workflow to start"

  local rid=""
  for _ in $(seq 1 24); do
    rid="$(gh run list --workflow fjord-cli-release.yml --branch "$TAG" --limit 1 --json databaseId --jq '.[0].databaseId // empty')"
    [ -n "$rid" ] && break
    sleep 5
  done
  [ -n "$rid" ] || die "the release workflow did not start for $TAG; look at the Actions tab"
  gh run watch "$rid" --exit-status ||
    die "release run $rid failed. If no release exists yet the tag may be moved; once one exists, cut the next version instead"

  # dist titles the release from the changelog heading ("X.Y.Z - date").
  gh release edit "$TAG" --title "$PACKAGE $VERSION" >/dev/null
  cmd_verify
}

cmd_verify() {
  local r tap_repo ok=yes assets latest formula
  r="$(repo)"
  tap_repo="$(tap)"
  say "verifying $TAG on $r"

  gh release view "$TAG" --repo "$r" >/dev/null 2>&1 || die "no release $TAG on $r"
  assets="$(gh release view "$TAG" --repo "$r" --json assets --jq '.assets[].name')"
  for t in "${TARGETS[@]}"; do
    grep -qx "$PACKAGE-$t.tar.xz" <<<"$assets" || { warn "missing archive for $t"; ok=no; }
  done
  grep -qx "$PACKAGE-installer.sh" <<<"$assets" || { warn "missing shell installer"; ok=no; }

  [ "$(gh release view "$TAG" --repo "$r" --json name --jq .name)" = "$PACKAGE $VERSION" ] ||
    { warn "release title is not '$PACKAGE $VERSION'"; ok=no; }
  latest="$(gh release view --repo "$r" --json tagName --jq .tagName)"
  [ "$latest" = "$TAG" ] || warn "'Latest' is $latest, not $TAG (fine only if a newer CLI release exists)"

  formula="$(gh api "repos/$tap_repo/contents/Formula/fjord.rb" -H 'Accept: application/vnd.github.raw' 2>/dev/null || true)"
  if [ -z "$formula" ]; then
    warn "no Formula/fjord.rb in $tap_repo; re-run the release run's 'publish-homebrew-formula' job"; ok=no
  else
    grep -q "version \"$VERSION\"" <<<"$formula" || { warn "tap formula is not at $VERSION"; ok=no; }
    [ "$(grep -c 'sha256 "' <<<"$formula")" -ge "${#TARGETS[@]}" ] ||
      { warn "tap formula lacks a sha256 for every archive"; ok=no; }
  fi

  local stag
  stag="$(schema_tag)"
  [ "$(schema_tag_state "$stag" "$TAG")" = same ] ||
    { warn "schema tag $stag is missing or differs from $TAG; vaults' \$schema URL is broken"; ok=no; }

  local c code
  for c in "${CRATES[@]}"; do
    code="$(curl -s -o /dev/null -w '%{http_code}' -A 'fjord-release-check' "https://crates.io/api/v1/crates/$c/$VERSION")"
    if [ "$code" = 200 ]; then say "crates.io: $c $VERSION published"
    else say "crates.io: $c $VERSION not published yet (manual step, RELEASING.md § crates.io)"
    fi
  done

  [ "$ok" = yes ] || die "verify found problems (above)"
  say "release $TAG verified"
}

case "$CMD" in
  check) cmd_check ;;
  prepare) cmd_prepare ;;
  tag) cmd_tag ;;
  verify) cmd_verify ;;
  *) usage ;;
esac
