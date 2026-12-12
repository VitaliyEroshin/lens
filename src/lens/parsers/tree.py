"""Shared Tree-sitter traversal, source lines, and IR construction."""

from abc import ABC, abstractmethod
from collections.abc import Callable, Collection, Iterable, Iterator, Mapping
from dataclasses import replace
from itertools import takewhile
from typing import ClassVar

from tree_sitter import Language, Node, Parser

from ..metrics.clones import structural_clone_lines
from ..repr import Code, Function, Kind, LocalReads, SourceFile

STATEMENTS = {
    "if_statement": Kind.IF,
    "try_statement": Kind.TRY,
    "return_statement": Kind.RETURN,
    "break_statement": Kind.BREAK,
    "continue_statement": Kind.CONTINUE,
    "conditional_expression": Kind.BRANCH,
}
REGIONS = {
    role: role
    for role in (
        "initializer",
        "condition",
        "consequence",
        "alternative",
        "body",
        "update",
    )
}
_DECISIONS = {Kind.IF, Kind.HANDLER, Kind.BRANCH, Kind.LOOP}


class TreeParser(ABC):
    grammar: ClassVar[Language]
    language: ClassVar[str]
    label: ClassVar[str]
    separator: ClassVar[str]
    named_scopes: ClassVar[Collection[str]]
    excluded: ClassVar[Callable[[Node], Node | None] | None] = None
    expression_boundaries: ClassVar[Collection[str]]
    expression_literals: ClassVar[Collection[str]]

    def __init__(self) -> None:
        self._parser = Parser(self.grammar)

    def parse(self, path: str, data: bytes) -> SourceFile:
        file, _, _ = self.parse_with_tree(path, data)
        return file

    def parse_with_tree(self, path: str, data: bytes) -> tuple[SourceFile, str, Node]:
        """Keep the original tree available for syntax-based style measurements."""
        source = self.decode(data).replace("\r\n", "\n").replace("\r", "\n")
        root = self._parser.parse(source.encode()).root_node
        if root.has_error:
            raise ValueError(f"{path}: {self.label} parse error")
        loc, code_lines = source_lines(root, source, self.excluded)
        functions = tuple(self.functions(root, code_lines))
        continuations = code_lines.intersection(self.continuation_lines(root))
        clones = structural_clone_lines(root, code_lines, self.expression_literals, self.excluded)
        file = SourceFile(
            path, self.language, loc, code_lines, functions, continuations, clones,
            code_lines.intersection(exception_lines(root)),
            self.unreachable_definitions(source),
        )
        return file, source, root

    @abstractmethod
    def is_expression(self, syntax: str) -> bool: ...

    def continuation_lines(self, root: Node) -> Iterator[int]:
        pending: list[tuple[Node, int | None]] = [(root, None)]
        while pending:
            node, start = pending.pop()
            syntax = node.type
            if syntax in {"comment", "line_continuation"}:
                continue
            if syntax in self.expression_boundaries:
                start = None
            row = node.start_point.row
            if start is None and self.is_expression(syntax):
                start = row
            if node.child_count and syntax not in self.expression_literals:
                pending.extend((child, start) for child in node.children)
            elif start is not None and row > start:
                yield row + 1

    def unreachable_definitions(self, source: str) -> tuple[range, ...] | None:
        return None

    def decode(self, data: bytes) -> str:
        return data.decode("utf-8-sig")

    @abstractmethod
    def function(
        self, node: Node, scope: str, code_lines: frozenset[int]
    ) -> Function | None: ...

    def functions(
        self, root: Node, code_lines: frozenset[int]
    ) -> Iterator[Function]:
        pending = [(root, "")]
        while pending:
            node, scope = pending.pop()
            if node.type == "function_definition":
                if function := self.function(node, scope, code_lines):
                    signature = takewhile(
                        lambda child: child.type not in _SIGNATURE_END,
                        node.children,
                    )
                    yield replace(
                        function,
                        code_chars=code_chars(node.children, self.excluded),
                        signature_chars=code_chars(signature, self.excluded),
                    )
                    scope = function.name + self.separator
            elif node.type in self.named_scopes:
                name = node.child_by_field_name("name")
                if name is not None and name.text:
                    scope += text(name) + self.separator
            pending.extend(
                (child, scope) for child in reversed(node.named_children)
            )


# The current node gives the concatenated output of its children.
type Parts = Callable[[Node], tuple[Code, ...]]


def lower(
    root: Node,
    emit: Callable[[Node, Parts], Code | tuple[Code, ...] | None],
    scopes: Collection[str],
) -> tuple[Code, ...]:
    """Lower children first. A transparent node leaves their output in place."""
    pending: list[tuple[Node, int | None]] = [(root, None)]
    output: list[Code] = []
    spans: dict[Node, tuple[int, int]] = {}

    def parts(node: Node) -> tuple[Code, ...]:
        start, stop = spans[node]
        return tuple(output[start:stop])

    while pending:
        node, start = pending.pop()
        if start is None:
            if node.type in scopes:
                spans[node] = (len(output), len(output))
                continue
            pending.append((node, len(output)))
            pending.extend(
                (child, None) for child in reversed(node.named_children)
            )
            continue
        spans[node] = (start, len(output))
        emitted = emit(node, parts)
        if emitted is not None:
            output[start:] = (
                (emitted,) if isinstance(emitted, Code) else emitted
            )
            spans[node] = (start, len(output))
        for child in node.named_children:
            del spans[child]
    return tuple(output)


def code(
    node: Node,
    kind: Kind,
    children: tuple[Code, ...] = (),
    *,
    name: str | None = None,
    decision: bool | None = None,
    role: str | None = None,
) -> Code:
    point = node.start_point
    if decision is None:
        decision = kind in _DECISIONS
    return Code(
        kind, point.row + 1, point.column + 1, children, name, decision, role
    )


def block(node: Node, children: Iterable[Code], role: str) -> Code:
    return code(node, Kind.BLOCK, tuple(children), role=role)


def call(node: Node, children: tuple[Code, ...]) -> Code:
    target = node.child_by_field_name("function")
    assert target is not None
    return code(node, Kind.CALL, children, name=text(target))


def definition(
    node: Node,
    name: str,
    body: Code,
    code_lines: frozenset[int],
    parameters: Iterable[Code],
    excluded: Iterable[int] = (),
    *,
    indent_regions: Iterable[range] = (),
    local_reads: Iterable[LocalReads] = (),
) -> Function:
    span = lines(node)
    own_lines = code_lines.intersection(span).difference(excluded)
    return Function(
        name,
        span.start,
        span.stop - 1,
        own_lines,
        body,
        tuple(parameters),
        tuple(indent_regions),
        tuple(local_reads),
    )


def children(
    node: Node,
    parts: Parts,
    roles: Mapping[str, str] = REGIONS,
) -> Iterator[Code]:
    for index, child in enumerate(node.named_children):
        field = node.field_name_for_named_child(index) or child.type
        role = roles.get(field)
        if role is None:
            yield from parts(child)
            continue
        items = parts(child)
        if len(items) == 1 and items[0].kind == Kind.BLOCK:
            region = items[0]
            yield replace(region, role=region.role or role)
        else:
            yield block(child, items, role)


def text(node: Node) -> str:
    assert node.text is not None
    return node.text.decode()


def named_nodes(root: Node, skip: Collection[str]) -> Iterator[Node]:
    pending = [root]
    while pending:
        node = pending.pop()
        if node.type not in skip:
            yield node
            pending.extend(reversed(node.named_children))


def lines(node: Node) -> range:
    point = node.end_point
    end = point.row + int(point.column > 0)
    return range(node.start_point.row + 1, end + 1)


_SIGNATURE_END = {":", "block", "compound_statement", "field_initializer_list", "try_statement"}


def code_chars(
    nodes: Iterable[Node], exclude: Callable[[Node], Node | None] | None = None
) -> int:
    count = 0
    pending = list(nodes)
    while pending:
        node = pending.pop()
        if node.type in {"comment", "function_definition"}:
            continue
        if node.child_count:
            skipped = exclude(node) if exclude else None
            pending.extend(child for child in node.children if child != skipped)
        else:
            count += sum(not char.isspace() for char in text(node))
    return count


def exception_lines(root: Node) -> set[int]:
    result: set[int] = set()
    for node in named_nodes(root, ()):
        if node.type in {"raise_statement", "throw_statement", "throw_expression"}:
            result.update(lines(node))
        elif node.type in {"try_statement", "except_clause", "catch_clause", "finally_clause"}:
            for child in node.children:
                if child.type in {"block", "compound_statement"}:
                    break
                if child.type != "comment":
                    result.update(lines(child))
    return result


def source_lines(
    root: Node,
    source: str,
    exclude: Callable[[Node], Node | None] | None = None,
) -> tuple[int, frozenset[int]]:
    physical = source.split("\n")
    code_lines: set[int] = set()
    pending = [root]
    while pending:
        node = pending.pop()
        if node.type == "comment" or node.start_byte == node.end_byte:
            continue
        if node.child_count:
            skipped = exclude(node) if exclude else None
            pending.extend(child for child in node.children if child != skipped)
        else:
            code_lines.update(lines(node))
    return (
        len(physical) - int(not physical[-1]),
        frozenset(line for line in code_lines if physical[line - 1].strip()),
    )
