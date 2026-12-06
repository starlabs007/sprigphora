#!/usr/bin/env python3
"""Make a large Markdown file to test the app by hand (issue #67).

The text is the same as in crates/sprig-ui/examples/preview_timing.rs: a
corpus, repeated and cut at a line end to at most the size.

    scripts/make_large_md.py 10 large.md            # dense: fixtures/markdown/
    scripts/make_large_md.py 10 large.md --normal   # docs/TDD.md, PRD.md, README.md
    scripts/make_large_md.py 0.5 a.md --source x.md y.md

Dense text has very small blocks (about 28,000 blocks per MB), so it is the
worst case for the preview. Normal text has about 2,700 blocks per MB.
"""

import argparse
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
MB = 1024 * 1024
DENSE_DIR = REPO / "fixtures" / "markdown"
NORMAL_FILES = [REPO / "docs" / "TDD.md", REPO / "docs" / "PRD.md", REPO / "README.md"]


def corpus(files: list[Path]) -> str:
    # One newline after each file, as preview_timing does.
    return "".join(f.read_text(encoding="utf-8") + "\n" for f in files)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("size_mb", type=float, help="size in MB (1 MB = 1,048,576 bytes)")
    parser.add_argument("output", type=Path, help="the file to write")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--normal", action="store_true", help="repeat TDD, PRD and README")
    group.add_argument("--source", type=Path, nargs="+", help="repeat these files")
    parser.add_argument("--force", action="store_true", help="replace the output file")
    args = parser.parse_args()

    if args.size_mb <= 0:
        parser.error("size_mb must be more than 0")
    if args.output.exists() and not args.force:
        parser.error(f"{args.output} exists; use --force to replace it")

    if args.source:
        files = args.source
    elif args.normal:
        files = NORMAL_FILES
    else:
        files = sorted(DENSE_DIR.glob("*.md"))
    one = corpus(files)
    if not one:
        parser.error("the corpus is empty")

    size = int(args.size_mb * MB)
    # Work in bytes: the size is in bytes, and the corpus is not all ASCII.
    data = one.encode("utf-8")
    out = data * (size // len(data) + 1)
    # Cut at the last line end at or before the size (always a whole
    # UTF-8 character, because the cut is after a newline).
    cut = out.rfind(b"\n", 0, size)
    out = out[: cut + 1] if cut >= 0 else out[:size]

    args.output.write_bytes(out)
    print(f"Wrote {args.output}: {len(out):,} bytes ({len(out) / MB:.2f} MB).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
