"""Write the links from the Python package to the Rust source.

The docstrings in `python/src/session_recorder` have lines of the form

    Rust source (OklWriter::write_custom):

which this script completes with a link to the line that defines the name. The
link is to the last commit that changed `src/`, as a file cannot name the commit
it is in. So commit a change of `src/` first, and then run

    python scripts/python_links.py

and commit what it writes. With `--check` nothing is written: the exit status is 1
if `src/` has changed since the commit of a link, or if a link is missing or is not
to the line that defines its name. A name that is not found once stops the script.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGE = ROOT / "python" / "src" / "session_recorder"
REPOSITORY = "https://github.com/OperantKit/session-recorder-rs"

LINK = re.compile(r"^( *Rust source \(([\w:]+)\):)(?: (\S+))?$", re.MULTILINE)


def linked_files() -> list[Path]:
    """The files with links."""
    files = sorted([*PACKAGE.rglob("*.py"), *PACKAGE.rglob("*.pyi")])
    return [path for path in files if LINK.search(path.read_text(encoding="utf-8"))]


def rust_files() -> dict[str, str]:
    """Path to text of the Rust source, without its tests."""
    paths = sorted((ROOT / "src").rglob("*.rs"))
    return {
        path.relative_to(ROOT).as_posix(): path.read_text(encoding="utf-8")
        for path in paths
        if path.name != "tests.rs"
    }


def definition(files: dict[str, str], name: str) -> str:
    """Where `name` (`read_log`, `OklWriter::write_custom`) is defined: `PATH#LLINE`."""
    owner, _, item = name.rpartition("::")
    places = []
    for path, text in files.items():
        blocks = [(0, text)]
        indent, kinds = "", "fn|struct|enum|trait|type|const|static"
        if owner:
            implementation = rf"^impl(?:<.*?>)? (?:\w+ for )?{owner}\b.*?^\}}"
            found = re.finditer(implementation, text, re.MULTILINE | re.DOTALL)
            blocks = [(block.start(), block[0]) for block in found]
            indent, kinds = "    ", "fn"
        pattern = rf"^{indent}(?:pub(?:\(\w+\))? )?(?:{kinds}) {item}\b"
        for start, block in blocks:
            for match in re.finditer(pattern, block, re.MULTILINE):
                line = text.count("\n", 0, start + match.start()) + 1
                places.append(f"{path}#L{line}")
    if len(places) != 1:
        raise LookupError(f"{name}: defined {len(places)} times in the Rust source")
    return places[0]


def relink(text: str, files: dict[str, str], commit: str) -> str:
    """`text` with every link written again."""
    base = f"{REPOSITORY}/blob/{commit}"
    return LINK.sub(lambda line: f"{line[1]} {base}/{definition(files, line[2])}", text)


def commits_in(text: str) -> set[str]:
    """The commits of the links; an empty one for a line without a link."""
    found = (re.match(rf"{REPOSITORY}/blob/(\w+)/", line[3] or "") for line in LINK.finditer(text))
    return {match[1] if match else "" for match in found}


def git(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True)


def last_change() -> str:
    """The last commit that changed `src/`, which must be as it is there."""
    if git("status", "--porcelain", "--", "src").stdout:
        sys.exit("error: commit the changes in src/ first")
    done = git("log", "-1", "--format=%H", "--", "src")
    if done.returncode:
        sys.exit(done.stderr)
    return done.stdout.strip()


def problems() -> list[str]:
    """What is wrong with the links."""
    texts = {path: path.read_text(encoding="utf-8") for path in linked_files()}
    commits = set().union(*map(commits_in, texts.values()))
    if len(commits) != 1 or commits == {""}:
        return [f"the links are to {len(commits)} commits, or some are missing"]
    (commit,) = commits
    files = rust_files()
    found = [
        f"{path.relative_to(ROOT)}: a link is not to the line that defines its name"
        for path, text in texts.items()
        if relink(text, files, commit) != text
    ]
    if (ROOT / ".git").exists():
        if git("merge-base", "--is-ancestor", commit, "HEAD").returncode:
            found.append(f"{commit} is not in the history (a shallow clone has too little of it)")
        elif git("diff", "--quiet", commit, "--", "src").returncode:
            found.append(f"src/ has changed since {commit}")
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description="Link the Python package to the Rust source.")
    parser.add_argument("--check", action="store_true", help="compare, do not write")
    if parser.parse_args().check:
        found = problems()
        for problem in found:
            print(problem, file=sys.stderr)
        return bool(found)
    commit, files = last_change(), rust_files()
    for path in linked_files():
        text = path.read_text(encoding="utf-8")
        written = relink(text, files, commit)
        if written != text:
            path.write_text(written, encoding="utf-8", newline="\n")
            print(f"wrote {path.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
