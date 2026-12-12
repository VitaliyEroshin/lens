"""Physical lines and source lines of code."""

from ..repr import Function, SourceFile


def loc(files: tuple[SourceFile, ...]) -> int:
    return sum(file.loc for file in files)


def sloc(source: SourceFile | Function) -> int:
    return len(source.code_lines)
