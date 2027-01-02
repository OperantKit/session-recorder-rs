"""The type stub of ``session_recorder._core`` and the links to the Rust source.

``scripts/python_links.py`` writes the links.
"""

from __future__ import annotations

import ast
import importlib.util
import inspect
import subprocess
import sys
from pathlib import Path
from types import ModuleType
from typing import Any

import pytest

import session_recorder
from session_recorder import BackgroundOklSink, OklSink, _core, medpc
from session_recorder import format as okl_format

ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPT = ROOT / "scripts" / "python_links.py"
# A source distribution has the files in other places.
pytestmark = pytest.mark.skipif(
    not (ROOT / "python" / "pyproject.toml").is_file(), reason="not a checkout of the repository"
)

# These only look at Python, or call a method that has a link.
WITHOUT_RUST = {"installed_versions", "write_header_from_meta"}


@pytest.fixture(scope="module")
def links() -> ModuleType:
    spec = importlib.util.spec_from_file_location("python_links", SCRIPT)
    assert spec is not None
    assert spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_links_are_to_the_present_source(links: ModuleType) -> None:
    assert links.problems() == [], "run scripts/python_links.py"


def test_every_name_of_the_stub_has_a_link(links: ModuleType) -> None:
    tree = ast.parse((links.PACKAGE / "_core.pyi").read_text(encoding="utf-8"))
    linked = set()
    name = ""
    for node in tree.body:
        doc = ""
        if isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant):
            doc = str(node.value.value)  # of the annotated name before it
        elif isinstance(node, ast.AnnAssign):
            name = ast.unparse(node.target)
        elif isinstance(node, ast.ClassDef | ast.FunctionDef):
            name, doc = node.name, ast.unparse(node)
        if name and "Rust source (" in doc:
            linked.add(name)
    public = {name for name in vars(_core) if not name.startswith("_")}
    assert public - linked == set()


def _functions() -> dict[str, object]:
    found: dict[str, Any] = {}
    for module in (session_recorder, okl_format, medpc):
        names = getattr(module, "__all__", vars(module))
        found |= {n: getattr(module, n) for n in names if inspect.isfunction(getattr(module, n))}
    found = {n: f for n, f in found.items() if f.__module__.startswith("session_recorder")}
    for sink in (OklSink, BackgroundOklSink):
        found |= dict(inspect.getmembers(sink, inspect.isfunction))
    return {n: f for n, f in found.items() if not n.startswith("_") and n not in WITHOUT_RUST}


@pytest.mark.parametrize("name", sorted(_functions()))
def test_every_public_function_has_a_link(name: str) -> None:
    doc = inspect.getdoc(_functions()[name]) or ""
    assert "Rust source (" in doc


def test_stub_agrees_with_the_module() -> None:
    """mypy's stubtest: names, parameters and defaults are those of the module."""
    pytest.importorskip("mypy.stubtest")
    done = subprocess.run(
        [sys.executable, "-m", "mypy.stubtest", "session_recorder._core"],
        capture_output=True,
        text=True,
        check=False,
    )
    assert done.returncode == 0, done.stdout + done.stderr


# -- The script, on a small Rust source ---------------------------------------

RUST = {
    "src/a.rs": """\
pub const NAME: &str = "n";

/// Read.
pub fn read_it<S>(x: S) {}

pub struct Sink<W> {
    out: W,
}

impl<W: Write> Sink<W> {
    /// Write.
    pub fn write(&mut self) {}
}

impl Other {
    fn write(&self) {}
}
""",
    "src/b.rs": "impl<W: Write> Take for Sink<W> {\n    fn take(&self) {}\n}\nfn private() {}\n",
}


@pytest.mark.parametrize(
    ("name", "place"),
    [
        ("NAME", "src/a.rs#L1"),
        ("read_it", "src/a.rs#L4"),
        ("Sink", "src/a.rs#L6"),
        ("Sink::write", "src/a.rs#L12"),
        ("Other::write", "src/a.rs#L16"),
        ("Sink::take", "src/b.rs#L2"),
        ("private", "src/b.rs#L4"),
    ],
)
def test_definition(links: ModuleType, name: str, place: str) -> None:
    assert links.definition(RUST, name) == place


@pytest.mark.parametrize("name", ["gone", "write", "Sink::gone", "Gone::write"])
def test_a_name_that_is_not_defined_once_stops_the_script(links: ModuleType, name: str) -> None:
    with pytest.raises(LookupError, match=name):
        links.definition(RUST, name)


def test_relink_writes_the_links_and_nothing_else(links: ModuleType) -> None:
    text = "def f():\n    '''Read.\n\n    Rust source (read_it): https://old\n    '''\n"
    written = links.relink(text, RUST, "c0ffee")
    link = "https://github.com/OperantKit/session-recorder-rs/blob/c0ffee/src/a.rs#L4"
    assert written == text.replace("https://old", link)
    assert links.relink(written, RUST, "c0ffee") == written
    assert links.commits_in(written) == {"c0ffee"}
    assert links.commits_in(text + "Rust source (NAME):\n") == {""}
