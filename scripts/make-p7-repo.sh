#!/usr/bin/env bash
# Make the git repository of the P-7 check in the app (TDD §9.4, issue
# #128): 100 folders of 1,000 Markdown files (100,000 files) in one commit,
# the same shape as `sprig-ui/examples/git_status_timing.rs`.
#
#   scripts/make-p7-repo.sh <folder> [changed]
#
# <folder> must not exist. [changed] (default 100) files get a new line
# after the commit, spread over all folders, so the Git panel and the
# badges have work. The commit has a fixed author and time, so the
# repository is the same on each run.
set -euo pipefail

if [[ $# -lt 1 || $# -gt 2 ]]; then
  echo "usage: $0 <folder> [changed]" >&2
  exit 2
fi
REPO=$1
CHANGED=${2:-100}
# The shape of the repository (P-7: "100,000 files").
FOLDERS=100
FILES_PER_FOLDER=1000
TOTAL=$((FOLDERS * FILES_PER_FOLDER))
if [[ -e "$REPO" ]]; then
  echo "$REPO exists" >&2
  exit 1
fi
if ((CHANGED < 0 || CHANGED > TOTAL)); then
  echo "changed must be 0 to $TOTAL" >&2
  exit 2
fi

mkdir -p "$REPO"
cd "$REPO"
for ((folder = 0; folder < FOLDERS; folder++)); do
  mkdir "d$folder"
  for ((file = 0; file < FILES_PER_FOLDER; file++)); do
    echo "$file" >"d$folder/f$file.md"
  done
done

export GIT_AUTHOR_NAME=P7 GIT_AUTHOR_EMAIL=p7@example.invalid
export GIT_COMMITTER_NAME=P7 GIT_COMMITTER_EMAIL=p7@example.invalid
export GIT_AUTHOR_DATE=2026-01-01T00:00:00Z GIT_COMMITTER_DATE=2026-01-01T00:00:00Z
git -c init.defaultBranch=main init -q
git add -A
git -c commit.gpgSign=false commit -qm "P-7 files"

# Files written in the same second as the index are "racily clean": git
# would read each one on every status, and the app never writes the index
# (F-11). Wait, then let a plain `git status` refresh the index once.
sleep 1
git status --porcelain >/dev/null

# Change files in all folders: file i goes to folder i % FOLDERS.
for ((ix = 0; ix < CHANGED; ix++)); do
  echo "changed" >>"d$((ix % FOLDERS))/f$((ix / FOLDERS)).md"
done
echo "$REPO: $TOTAL files, $CHANGED changed"
