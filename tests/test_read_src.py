from pathlib import Path

import pytest

from lens.read_src import read_src
from lens.repr import SourceFile


class RecordingParser:
    def __init__(self, language: str):
        self.language = language
        self.inputs: dict[str, bytes] = {}

    def parse(self, path: str, data: bytes) -> SourceFile:
        self.inputs[path] = data
        return SourceFile(path, self.language, 0, frozenset(), ())


def test_snapshot_dispatches_sorted_relative_paths(tmp_path: Path):
    python = RecordingParser("python")
    cpp = RecordingParser("cpp")
    parsers = {".py": python, ".cpp": cpp}
    inputs = {
        "z.py": b"python",
        "nested/a.cpp": b"cpp",
        "nested/notes.txt": b"ignored format",
        ".git/hooks/setup.py": b"ignored directory",
        ".venv/site.cpp": b"ignored directory",
        "__pycache__/cached.py": b"ignored directory",
    }
    for relative, data in inputs.items():
        path = tmp_path / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    (tmp_path / "linked.cpp").symlink_to(tmp_path / "nested/a.cpp")
    (tmp_path / "linked_dir").symlink_to(
        tmp_path / "nested", target_is_directory=True
    )

    files = read_src(tmp_path, parsers)

    assert [(file.path, file.language) for file in files] == [
        ("nested/a.cpp", "cpp"),
        ("z.py", "python"),
    ]
    assert python.inputs == {"z.py": b"python"}
    assert cpp.inputs == {"nested/a.cpp": b"cpp"}


def test_single_file_dispatch(tmp_path: Path):
    path = tmp_path / "sample.src"
    path.write_bytes(b"source")
    parser = RecordingParser("fixture")

    assert read_src(path, {}) == ()
    (file,) = read_src(path, {".src": parser})
    assert file.path == "sample.src"
    assert parser.inputs == {"sample.src": b"source"}


def test_missing_snapshot_raises(tmp_path: Path):
    with pytest.raises(FileNotFoundError):
        read_src(tmp_path / "missing", {})
