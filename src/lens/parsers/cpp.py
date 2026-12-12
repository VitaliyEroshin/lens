"""Extract code facts using the C++ grammar."""

from collections import ChainMap, defaultdict
from collections.abc import Iterator
from itertools import chain

import tree_sitter_cpp
from tree_sitter import Language, Node

from ..repr import Code, Function, Kind, LocalReads
from . import tree

_FUNCTION = "function_definition"
_TYPES = {"class_specifier", "struct_specifier", "union_specifier"}
_SCOPES = _TYPES | {_FUNCTION, "lambda_expression"}
_LOOPS = {
    "for_statement": "for",
    "for_range_loop": "range-for",
    "while_statement": "while",
    "do_statement": "do-while",
}
_NAMES = _LOOPS | {"case_statement": "case"}
_KINDS = {
    **tree.STATEMENTS,
    "compound_statement": Kind.BLOCK,
    "field_initializer_list": Kind.BLOCK,
    "catch_clause": Kind.HANDLER,
    "co_return_statement": Kind.RETURN,
    "throw_statement": Kind.RAISE,
    "case_statement": Kind.BRANCH,
    **dict.fromkeys(_LOOPS, Kind.LOOP),
}
_DECISION_FIELDS = {"for_statement": "condition", "case_statement": "value"}
_BLOCK_ROLES = {"field_initializer_list": "initializer"}
_DECLARATIONS = {
    "declaration",
    "parameter_declaration",
    "optional_parameter_declaration",
    "variadic_parameter_declaration",
    "for_range_loop",
}
_SHORT_CIRCUIT = {"&&", "||", "and", "or"}
_FUNCTION_BODY = {
    "compound_statement",
    "try_statement",
    "field_initializer_list",
}
_LOCAL_SCOPES = _LOOPS.keys() | {
    "compound_statement",
    "if_statement",
    "switch_statement",
    "catch_clause",
}


class CppParser(tree.TreeParser):
    grammar = Language(tree_sitter_cpp.language())
    language = "cpp"
    label = "C++"
    separator = "::"
    named_scopes = _TYPES | {"namespace_definition"}
    expression_boundaries = {
        "compound_statement",
        "field_declaration_list",
        "parameter_list",
    }
    expression_literals = {
        "char_literal",
        "string_literal",
        "raw_string_literal",
    }

    def is_expression(self, syntax: str) -> bool:
        return syntax.endswith("_expression") or syntax in {
            "condition_clause",
            "initializer_list",
            "concatenated_string",
        }

    def function(
        self, node: Node, scope: str, code_lines: frozenset[int]
    ) -> Function | None:
        declarator = node.child_by_field_name("declarator")
        parts = [
            child
            for child in node.named_children
            if child.type in _FUNCTION_BODY
        ]
        if declarator is None or not parts:
            return None
        declarators = tuple(_declarators(declarator))
        name = tree.text(declarators[-1])
        qualified = name[2:] if name.startswith("::") else scope + name
        *initializers, body = parts
        initializers_ir = chain.from_iterable(
            tree.lower(node, _emit, _SCOPES) for node in initializers
        )
        contents = chain(
            initializers_ir, _body_parts(body, tree.lower(body, _emit, _SCOPES))
        )
        body_ir = tree.block(body, contents, "body")
        return tree.definition(
            node,
            qualified,
            body_ir,
            code_lines,
            _parameters(declarators),
            indent_regions=_indent_regions(body),
            local_reads=_local_reads(tuple(parts), body_ir),
        )


def _embedded_body(parent: Node, child: Node) -> bool:
    if child.type in {"comment", "compound_statement"}:
        return False
    if parent.type == "else_clause":
        return child.type != "if_statement"
    if parent.type == "if_statement":
        return child == parent.child_by_field_name("consequence")
    return parent.type in _LOOPS and child == parent.child_by_field_name("body")


def _indent_regions(body: Node) -> Iterator[range]:
    for node in tree.named_nodes(body, _SCOPES):
        if node.type == "compound_statement":
            statements = [
                child
                for child in node.named_children
                if child.type != "comment"
            ]
            if statements:
                yield range(
                    tree.lines(statements[0]).start,
                    tree.lines(statements[-1]).stop,
                )
        else:
            for child in node.named_children:
                if _embedded_body(node, child):
                    yield tree.lines(child)


def _local_reads(roots: tuple[Node, ...], ir: Code) -> Iterator[LocalReads]:
    bindings = {
        (node.line, node.column)
        for node in ir.walk()
        if node.kind == Kind.DECLARE
    }
    declarations: dict[tuple[int, int], str] = {}
    reads: dict[tuple[int, int], list[int]] = defaultdict(list)
    outer: ChainMap[str, tuple[int, int]] = ChainMap()
    pending = [(node, outer) for node in reversed(roots)]
    while pending:
        node, scope = pending.pop()
        if node.type in _SCOPES:
            continue
        if node.type in _LOCAL_SCOPES:
            scope = scope.new_child()
        if node.type == "identifier":
            name = tree.text(node)
            row, column = node.start_point
            point = (row + 1, column + 1)
            if point in bindings:
                declarations[point] = name
                scope[name] = point
            elif name in scope and _is_read(node):
                reads[scope[name]].append(point[0])

        children = node.named_children
        if node.type == "for_range_loop":
            # The range expression uses the surrounding scope.
            if iterable := node.child_by_field_name("right"):
                children.remove(iterable)
                children.insert(0, iterable)
        pending.extend(
            (child, scope.new_child() if _embedded_body(node, child) else scope)
            for child in reversed(children)
        )
    for point, name in declarations.items():
        yield LocalReads(name, point[0], tuple(reads[point]))


def _is_read(node: Node) -> bool:
    parent = node.parent
    while parent is not None and parent.type == "parenthesized_expression":
        node, parent = parent, parent.parent
    if parent is None or parent.type == "qualified_identifier":
        return False
    if (
        parent.type == "assignment_expression"
        and node == parent.child_by_field_name("left")
    ):
        operator = parent.child_by_field_name("operator")
        return operator is None or tree.text(operator) != "="
    return True


def _declarators(node: Node | None) -> Iterator[Node]:
    wrappers = {
        "parenthesized_declarator",
        "reference_declarator",
        "variadic_declarator",
    }
    while node is not None:
        yield node
        inner = node.child_by_field_name("declarator")
        if inner is None and node.type in wrappers:
            inner = next(reversed(node.named_children), None)
        node = inner


def _parameters(declarators: tuple[Node, ...]) -> Iterator[Code]:
    for part in reversed(declarators):
        if params := part.child_by_field_name("parameters"):
            for param in params.named_children:
                yield from _declarations(param)
            return


def _declarations(node: Node) -> Iterator[Code]:
    for part in node.children_by_field_name("declarator"):
        chain = tuple(_declarators(part))
        target = chain[-1]
        if len(chain) > 1 and chain[-2].type == "function_declarator":
            continue
        if target.type == "structured_binding_declarator":
            for child in target.named_children:
                yield tree.code(child, Kind.DECLARE, name=tree.text(child))
        elif target.type == "identifier":
            yield tree.code(target, Kind.DECLARE, name=tree.text(target))


def _body_parts(node: Node, items: tuple[Code, ...]) -> tuple[Code, ...]:
    if node.type == "compound_statement":
        (compound,) = items
        return compound.children
    return items


def _emit(node: Node, parts: tree.Parts) -> Code | tuple[Code, ...] | None:
    syntax = node.type
    if syntax == "binary_expression":
        operator = node.child_by_field_name("operator")
        assert operator is not None
        if operator.type in _SHORT_CIRCUIT:
            return tree.code(node, Kind.BRANCH, parts(node))
        return None
    if syntax == "else_clause":
        (statement,) = (
            child for child in node.named_children if child.type != "comment"
        )
        role = "alternative" if statement.type == "if_statement" else "else"
        return tree.block(
            statement, _body_parts(statement, parts(statement)), role
        )
    if syntax == "call_expression":
        return tree.call(node, parts(node))
    if kind := _KINDS.get(syntax):
        decision = None
        if field := _DECISION_FIELDS.get(syntax):
            decision = node.child_by_field_name(field) is not None
        bindings = _declarations(node) if syntax in _DECLARATIONS else ()
        nested = (*bindings, *tree.children(node, parts))
        return tree.code(
            node,
            kind,
            nested,
            name=_NAMES.get(syntax),
            decision=decision,
            role=_BLOCK_ROLES.get(syntax),
        )
    if syntax in _DECLARATIONS:
        return (*_declarations(node), *parts(node))
    return None
