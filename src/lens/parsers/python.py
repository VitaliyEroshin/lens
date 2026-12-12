"""Extract code facts using the Python grammar."""

import tokenize
from collections import defaultdict
from collections.abc import Iterator
from dataclasses import replace
from io import BytesIO

import tree_sitter_python
from tree_sitter import Language, Node

from ..metrics.reachability import unreachable_definitions
from ..repr import Code, Function, Kind, LocalReads
from . import tree

_FUNCTION = "function_definition"
_CLASS = "class_definition"
_SCOPES = {_FUNCTION, _CLASS, "lambda"}
_LOOPS = {
    "for_statement": "for",
    "while_statement": "while",
    "for_in_clause": "comprehension",
}
_COMPREHENSIONS = {
    "list_comprehension",
    "set_comprehension",
    "dictionary_comprehension",
    "generator_expression",
}
_EXPRESSIONS = _COMPREHENSIONS | {
    "attribute",
    "await",
    "binary_operator",
    "boolean_operator",
    "call",
    "comparison_operator",
    "concatenated_string",
    "conditional_expression",
    "dictionary",
    "expression_list",
    "lambda",
    "list",
    "named_expression",
    "not_operator",
    "parenthesized_expression",
    "set",
    "subscript",
    "tuple",
    "unary_operator",
}
_KINDS = {
    **tree.STATEMENTS,
    "block": Kind.BLOCK,
    "elif_clause": Kind.IF,
    "except_clause": Kind.HANDLER,
    "except_group_clause": Kind.HANDLER,
    "raise_statement": Kind.RAISE,
    "boolean_operator": Kind.BRANCH,
    "if_clause": Kind.BRANCH,
}
_PATTERNS = {
    "pattern_list",
    "tuple_pattern",
    "list_pattern",
    "tuple",
    "list",
    "list_splat_pattern",
    "dictionary_splat_pattern",
    "as_pattern_target",
}
_TARGETS = {
    "assignment": "left",
    "augmented_assignment": "left",
    "named_expression": "name",
    "as_pattern": "alias",
}
_HANDLER_REGIONS = {"block": "body"}
_CLAUSE_ROLES = {"else_clause": "else", "finally_clause": "finally"}


def _docstring(node: Node) -> Node | None:
    if node.type == "block":
        parent = node.parent
        assert parent is not None
        if parent.type not in {_CLASS, _FUNCTION}:
            return None
    elif node.type != "module":
        return None
    first = next((c for c in node.named_children if c.type != "comment"), None)
    if first is None or first.type != "expression_statement":
        return None
    pending = list(first.named_children)
    while pending:
        value = pending.pop()
        if value.type == "string":
            prefix = tree.text(value.named_children[0]).rstrip("'\"").lower()
            if prefix not in {"", "r", "u"}:
                return None
        elif value.type in {"parenthesized_expression", "concatenated_string"}:
            pending.extend(value.named_children)
        elif value.type != "comment":
            return None
    return first


class PythonParser(tree.TreeParser):
    grammar = Language(tree_sitter_python.language())
    language = "python"
    label = "Python"
    separator = "."
    named_scopes = {_CLASS}
    excluded = staticmethod(_docstring)
    unreachable_definitions = staticmethod(unreachable_definitions)
    expression_boundaries = {"block", "parameters", "lambda_parameters"}
    expression_literals = {"string"}

    def is_expression(self, syntax: str) -> bool:
        return syntax in _EXPRESSIONS

    def decode(self, data: bytes) -> str:
        encoding, _ = tokenize.detect_encoding(BytesIO(data).readline)
        return data.decode(encoding)

    def function(
        self, node: Node, scope: str, code_lines: frozenset[int]
    ) -> Function:
        name = node.child_by_field_name("name")
        body = node.child_by_field_name("body")
        params = node.child_by_field_name("parameters")
        assert name is not None and body is not None and params is not None
        (lowered_body,) = tree.lower(body, _emit, _SCOPES)
        parameters = tuple(_parameters(params))
        return tree.definition(
            node,
            scope + tree.text(name),
            replace(lowered_body, role="body"),
            code_lines,
            parameters,
            _nested_lines(body),
            indent_regions=(
                tree.lines(node)
                for node in tree.named_nodes(body, _SCOPES)
                if node.type == "block"
            ),
            local_reads=_local_reads(body, lowered_body, parameters),
        )


def _nested_lines(body: Node) -> Iterator[int]:
    pending = list(body.named_children)
    while pending:
        node = pending.pop()
        if node.type == _FUNCTION:
            yield from tree.lines(node)
        else:
            pending.extend(node.named_children)


def _parameters(node: Node) -> Iterator[Code]:
    for param in node.named_children:
        target = param.child_by_field_name("name") or param
        if target.type == "typed_parameter":
            target = target.named_children[0]
        yield from _bindings(target)


def _bindings(target: Node | None) -> Iterator[Code]:
    if target is None:
        return
    if target.type == "identifier":
        yield tree.code(target, Kind.BIND, name=tree.text(target))
    elif target.type in _PATTERNS:
        for child in target.named_children:
            yield from _bindings(child)


_NAME_FIELDS = {"attribute": "attribute", "keyword_argument": "name"}
_IMPORTS = {
    "import_statement",
    "import_from_statement",
    "future_import_statement",
}


def _local_reads(
    body: Node, ir: Code, parameters: tuple[Code, ...]
) -> Iterator[LocalReads]:
    bindings = {
        (node.line, node.column) for node in ir.walk() if node.kind == Kind.BIND
    }
    external = {node.name for node in parameters}
    first: dict[str, int] = {}
    reads: dict[str, list[int]] = defaultdict(list)
    for node, hidden in _local_nodes(body):
        if node.type in {"global_statement", "nonlocal_statement"}:
            external.update(map(tree.text, node.named_children))
        if node.type != "identifier":
            continue
        name = tree.text(node)
        if hidden is not None and name in hidden:
            continue
        line, column = node.start_point
        line += 1
        parent = node.parent
        assert parent is not None
        if (line, column + 1) in bindings:
            if hidden is None:
                first[name] = min(first.get(name, line), line)
            if parent.type != "augmented_assignment":
                continue
        if field := _NAME_FIELDS.get(parent.type):
            if node == parent.child_by_field_name(field):
                continue
        reads[name].append(line)
    for name in sorted(first.keys() - external):
        declaration = first[name]
        yield LocalReads(
            name,
            declaration,
            tuple(sorted(line for line in reads[name] if line >= declaration)),
        )


def _local_nodes(body: Node) -> Iterator[tuple[Node, frozenset[str] | None]]:
    pending: list[tuple[Node, frozenset[str] | None]] = [(body, None)]
    while pending:
        node, hidden = pending.pop()
        if node.type in _SCOPES or node.type in _IMPORTS:
            continue
        if node.type in _COMPREHENSIONS:
            pending.extend(reversed(tuple(_comprehension_reads(node, hidden))))
        else:
            yield node, hidden
            pending.extend(
                (child, hidden) for child in reversed(node.named_children)
            )


def _comprehension_reads(
    node: Node, hidden: frozenset[str] | None
) -> Iterator[tuple[Node, frozenset[str]]]:
    hidden = hidden or frozenset()
    body = node.child_by_field_name("body")
    assert body is not None
    for child in node.named_children:
        if child.type == "for_in_clause":
            target = child.child_by_field_name("left")
            for iterable in child.children_by_field_name("right"):
                yield iterable, hidden
            hidden = hidden.union(
                binding.name for binding in _bindings(target) if binding.name
            )
        elif child.type == "if_clause":
            yield child, hidden
    yield body, hidden


def _comprehension(node: Node, parts: tree.Parts) -> tuple[Code, ...]:
    expression = node.child_by_field_name("body")
    assert expression is not None
    tail = parts(expression)
    for clause in reversed(node.named_children):
        if clause.type not in {"if_clause", "for_in_clause"}:
            continue
        (part,) = parts(clause)
        if part.kind == Kind.LOOP:
            tail = (replace(part, children=(*part.children, *tail)),)
        else:
            tail = (part, *tail)
    return tail


def _emit(node: Node, parts: tree.Parts) -> Code | tuple[Code, ...] | None:
    syntax = node.type
    if syntax in _COMPREHENSIONS:
        return _comprehension(node, parts)
    if clause_role := _CLAUSE_ROLES.get(syntax):
        body = next(
            child for child in node.named_children if child.type == "block"
        )
        (suite,) = parts(body)
        return replace(suite, role=clause_role)
    if field := _TARGETS.get(syntax):
        return (*_bindings(node.child_by_field_name(field)), *parts(node))
    if syntax == "call":
        return tree.call(node, parts(node))
    if loop := _LOOPS.get(syntax):
        bindings = _bindings(node.child_by_field_name("left"))
        nested = (*bindings, *tree.children(node, parts))
        return tree.code(node, Kind.LOOP, nested, name=loop)
    if kind := _KINDS.get(syntax):
        nested = (
            tree.children(node, parts, _HANDLER_REGIONS)
            if kind == Kind.HANDLER
            else tree.children(node, parts)
        )
        return tree.code(node, kind, tuple(nested))
    if syntax == "case_clause":
        decision = tree.text(node.named_children[0]) != "_"
        return tree.code(
            node, Kind.BRANCH, parts(node), name="case", decision=decision
        )
    return None
