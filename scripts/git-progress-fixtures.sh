#!/usr/bin/env bash
# Write the stderr of the remote commands, with `--progress`, for the
# progress parser tests (TDD §13.4, issue #147) for one git:
# fixtures/git/progress/<scenario>.<label>.txt
#
#   scripts/git-progress-fixtures.sh /path/to/git
#
# <label> is the git version, with "-apple" for Apple git. The remote is a
# local bare repository (no network). The files keep git's bytes: lines
# that git writes again end with `\r`.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <git>" >&2
  exit 2
fi
GIT=$1
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT="$ROOT/fixtures/git/progress"
mkdir -p "$OUT"

version_text=$("$GIT" --version)
label=$(echo "$version_text" | sed -E 's/^git version ([0-9]+\.[0-9]+(\.[0-9]+)?).*/\1/')
if [[ "$version_text" == *"Apple Git"* ]]; then
  label="$label-apple"
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/git-progress.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
# No `//` (a TMPDIR that ends with `/`), as git prints the path.
WORK=$(cd "$WORK" && pwd)
# No system or user config, a fixed author and time.
export HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/home" GIT_CONFIG_NOSYSTEM=1 LC_ALL=C
export GIT_AUTHOR_NAME=Test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=test@example.invalid
export GIT_AUTHOR_DATE=2026-01-01T00:00:00Z GIT_COMMITTER_DATE=2026-01-01T00:00:00Z
export GIT_TERMINAL_PROMPT=0
mkdir -p "$HOME"

git() {
  "$GIT" -c init.defaultBranch=main -c commit.gpgSign=false "$@"
}

# Some files, so each phase has more than one step.
add_files() {
  local prefix=$1
  for i in $(seq 1 20); do
    printf '%s %s\n' "$prefix" "$i" >"$prefix-$i.md"
  done
}

cd "$WORK"
git init -q --bare origin.git
git init -q a
(cd a && add_files first && git add -A && git commit -qm first)
git -C a remote add origin "$WORK/origin.git"
git -C a push -q -u origin main 2>/dev/null
git clone -q origin.git b 2>/dev/null
(cd a && add_files second && git add -A && git commit -qm second && git push -q 2>/dev/null)

# The temp folder as git prints it (symbolic links resolved or not) is
# replaced by /work: the same files on each run and machine.
work_real=$(cd "$WORK" && pwd -P)
fixed_paths() {
  sed -e "s|$work_real|/work|g" -e "s|$WORK|/work|g" >"$1"
}

# The commands of `CliGitBackend` (TDD §10.3).
git -C b --no-pager -c color.ui=false fetch --progress 2>&1 \
  | fixed_paths "$OUT/fetch.$label.txt"
(cd a && add_files fourth && git add -A && git commit -qm fourth && git push -q 2>/dev/null)
git -C b --no-pager -c color.ui=false pull --progress --no-edit \
  2>&1 >/dev/null | fixed_paths "$OUT/pull.$label.txt"
(cd b && add_files third && git add -A && git commit -qm third)
git -C b --no-pager -c color.ui=false push --progress 2>&1 \
  | fixed_paths "$OUT/push.$label.txt"

echo "wrote $OUT/{fetch,pull,push}.$label.txt ($version_text)"
