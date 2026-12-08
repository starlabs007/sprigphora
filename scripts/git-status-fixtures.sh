#!/usr/bin/env bash
# Write the porcelain v2 status samples of the parser snapshot tests
# (TDD §13.4, issue #121) for one git: fixtures/git/<scenario>.<label>.z
#
#   scripts/git-status-fixtures.sh /path/to/git
#
# <label> is the git version, with "-apple" for Apple git. Run it once for
# each git in fixtures/git/README.md. The repositories have a fixed author,
# time and content, so all gits give the same commit ids and the same
# parsed status (the test checks this).
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <git>" >&2
  exit 2
fi
GIT=$1
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT="$ROOT/fixtures/git"

version_text=$("$GIT" --version)
label=$(echo "$version_text" | sed -E 's/^git version ([0-9]+\.[0-9]+(\.[0-9]+)?).*/\1/')
if [[ "$version_text" == *"Apple Git"* ]]; then
  label="$label-apple"
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/git-fixtures.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
# No system or user config, a fixed author and time.
export HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/home" GIT_CONFIG_NOSYSTEM=1 LC_ALL=C
export GIT_AUTHOR_NAME=Test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=test@example.invalid
export GIT_AUTHOR_DATE=2026-01-01T00:00:00Z GIT_COMMITTER_DATE=2026-01-01T00:00:00Z
mkdir -p "$HOME"

git() {
  "$GIT" -c init.defaultBranch=main -c commit.gpgSign=false \
    -c protocol.file.allow=always "$@"
}

# The command of `CliGitBackend::status`, with the environment of
# TDD §10.3.
status() {
  GIT_OPTIONAL_LOCKS=0 GIT_TERMINAL_PROMPT=0 "$GIT" -C "$1" --no-pager \
    -c color.ui=false -c core.quotepath=false \
    status --porcelain=v2 --branch -z --untracked-files=all
}

# Scenario "full": upstream ahead 1 and behind 2, a merge with conflicts,
# staged and unstaged changes, a rename, a type change, a changed
# submodule, untracked files with spaces and non-ASCII names.
cd "$WORK"
git init -q lib
echo lib >lib/lib.md
git -C lib add -A && git -C lib commit -qm lib
git init -q --bare origin.git
git clone -q origin.git w 2>/dev/null
cd w
printf 'base\n' >both.md
printf 'base\n' >theirs-deleted.md
printf 'same content for the rename\n' >'old name.md'
printf 'm\n' >modified.md
printf 'd\n' >deleted.md
printf 't\n' >type.md
printf 's\n' >staged.md
# A relative URL (to origin.git), so .gitmodules and the commit ids do not
# hold the temp folder path.
git submodule add -q ../lib sub
git add -A && git commit -qm base
git push -q -u origin main 2>/dev/null
git clone -q "$WORK/origin.git" "$WORK/theirs" 2>/dev/null
(
  cd "$WORK/theirs"
  echo b >b.md && git add -A && git commit -qm 'theirs 1'
  echo c >c.md && git add -A && git commit -qm 'theirs 2'
  git push -q 2>/dev/null
)
git checkout -q -b other
printf 'other\n' >both.md
printf 'other\n' >added.md
printf 'other only\n' >from-other.md
git rm -q theirs-deleted.md
git add -A && git commit -qm other
git checkout -q main
printf 'main\n' >both.md
printf 'main\n' >added.md
printf 'main\n' >theirs-deleted.md
git add -A && git commit -qm main
git fetch -q
git merge -q other >/dev/null 2>&1 && { echo "merge must conflict" >&2; exit 1; }
git mv 'old name.md' 'new name.md'
printf 's2\n' >staged.md && git add staged.md
printf 'm2\n' >modified.md
rm deleted.md
rm type.md && ln -s staged.md type.md
printf 'changed\n' >sub/lib.md
printf 'new\n' >sub/new.md
mkdir -p 'new folder/deep' 'ünï'
printf 'n\n' >'new folder/deep/file.md'
printf 'ü\n' >'ünï/cødé 文件.md'
status "$WORK/w" >"$OUT/full.$label.z"

# Scenario "initial": no commit yet, one staged file, one untracked file.
cd "$WORK"
git init -q initial
printf 'a\n' >initial/a.md
printf 'b\n' >initial/b.md
git -C initial add a.md
status "$WORK/initial" >"$OUT/initial.$label.z"

echo "wrote $OUT/{full,initial}.$label.z ($version_text)"
