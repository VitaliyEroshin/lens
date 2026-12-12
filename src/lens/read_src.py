"""Read one snapshot and dispatch each supported file to its parser."""

from collections.abc import Iterator, Mapping
from pathlib import Path

from .parsers import Parser
from .repr import SourceFile

_EXCLUDED_DIRS = {".git", ".venv", "__pycache__"}


def read_src(
    path: Path, parsers: Mapping[str, Parser]
) -> tuple[SourceFile, ...]:
    files = [parser.parse(relative, file.read_bytes())
             for relative, file, parser in source_paths(path, parsers)]
    return tuple(sorted(files, key=lambda file: file.path))


def source_paths(path: Path, parsers: Mapping[str, Parser]) -> Iterator[tuple[str, Path, Parser]]:
    base, candidates = (
        (path.parent, (path,)) if path.is_file() else (path, _files(path))
    )
    for file in candidates:
        parser = parsers.get(file.suffix)
        if parser is not None:
            yield file.relative_to(base).as_posix(), file, parser


def _files(path: Path) -> Iterator[Path]:
    for directory, dirs, names in path.walk(on_error=_raise):
        dirs[:] = [name for name in dirs if name not in _EXCLUDED_DIRS]
        for name in names:
            file = directory / name
            if file.is_file() and not file.is_symlink():
                yield file


def _raise(error: OSError) -> None:
    raise error
