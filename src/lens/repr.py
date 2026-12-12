"""Language-independent facts about a source file."""

from __future__ import annotations

from collections.abc import Iterator
from dataclasses import dataclass
from enum import StrEnum


class Kind(StrEnum):
    BLOCK = "block"
    IF = "if"
    LOOP = "loop"
    TRY = "try"
    HANDLER = "handler"
    CALL = "call"
    BIND = "bind"
    DECLARE = "declare"
    RETURN = "return"
    RAISE = "raise"
    BREAK = "break"
    CONTINUE = "continue"
    BRANCH = "branch"


@dataclass(frozen=True)
class Code:
    kind: Kind
    line: int
    column: int
    children: tuple[Code, ...] = ()
    name: str | None = None
    decision: bool = False
    role: str | None = None

    def walk(self) -> Iterator[Code]:
        pending: list[Code] = [self]
        while pending:
            node = pending.pop()
            yield node
            pending.extend(reversed(node.children))


@dataclass(frozen=True)
class LocalReads:
    name: str
    declaration: int
    reads: tuple[int, ...]


@dataclass(frozen=True)
class Function:
    name: str
    start: int
    end: int
    code_lines: frozenset[int]
    body: Code
    parameters: tuple[Code, ...] = ()
    indent_regions: tuple[range, ...] = ()
    local_reads: tuple[LocalReads, ...] = ()
    code_chars: int = 0
    signature_chars: int = 0

    @property
    def body_chars(self) -> int:
        return self.code_chars - self.signature_chars


@dataclass(frozen=True)
class SourceFile:
    path: str
    language: str
    loc: int
    code_lines: frozenset[int]
    functions: tuple[Function, ...]
    expression_continuation_lines: frozenset[int] = frozenset()
    clone_lines: frozenset[int] = frozenset()
    exception_lines: frozenset[int] = frozenset()
    unreachable_definitions: tuple[range, ...] | None = None
