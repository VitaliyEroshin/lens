"""Syntax measurements shared by whole snapshots and selected source lines."""

from collections import Counter, defaultdict

from tree_sitter import Node

from ..parsers.tree import TreeParser, lines

_SCOPE_END = {"class_definition", "class_specifier", "struct_specifier", "lambda", "lambda_expression"}
_EXITS = {"return_statement", "raise_statement", "throw_statement", "continue_statement", "break_statement"}
_BLOCKS = {"block", "compound_statement"}
_CONDITIONALS = {"if_statement", "elif_clause"}
_BOOLEANS = {"and", "or", "&&", "||"}


def one_exit(node: Node | None) -> bool:
    if node is None:
        return False
    if node.type in _BLOCKS:
        commands = [child for child in node.named_children if child.type != "comment"]
        return len(commands) == 1 and commands[0].type in _EXITS
    return node.type in _EXITS


def condition_tokens(root: Node) -> tuple[bytes, ...]:
    pending = [root]
    tokens = []
    while pending:
        node = pending.pop()
        if node.type in {"comment", "line_continuation"}:
            continue
        if node.child_count:
            pending.extend(reversed(node.children))
        elif node.text:
            tokens.append(node.text)
    return tuple(tokens)


def syntax_facts(root: Node, parser: TreeParser):
    comments, docstrings, guard_lines, predicate_lines = set(), set(), set(), set()
    literal_chars, boolean_ops = Counter(), Counter()
    predicates = defaultdict(list)
    pending = [(root, None)]
    while pending:
        node, function = pending.pop()
        kind = node.type
        if kind == "comment":
            comments.update(lines(node))
            continue
        if kind == "function_definition":
            function = node.start_byte
        elif kind in _SCOPE_END:
            function = None
        if kind in parser.expression_literals and kind != "char_literal":
            for line, text in enumerate(node.text.decode().split("\n"), node.start_point.row + 1):
                literal_chars[line] += sum(not ch.isspace() for ch in text)
            continue
        if kind in {"boolean_operator", "binary_expression"}:
            operator = node.child_by_field_name("operator")
            if operator is not None and operator.type in _BOOLEANS:
                boolean_ops[operator.start_point.row + 1] += 1
        if function is not None and kind in _CONDITIONALS:
            condition = node.child_by_field_name("condition")
            if condition is not None:
                header = range(node.start_point.row + 1, lines(condition).stop)
                predicate_lines.update(header)
                predicates[function, condition_tokens(condition)].append(header)
                if one_exit(node.child_by_field_name("consequence")):
                    guard_lines.update(header)
        excluded = parser.excluded(node) if parser.excluded else None
        if excluded is not None:
            docstrings.update(lines(excluded))
        pending.extend((child, function) for child in reversed(node.named_children) if child != excluded)

    repeated = {
        line for occurrences in predicates.values() if len(occurrences) > 1
        for occurrence in occurrences for line in occurrence
    }
    return comments, docstrings, guard_lines, predicate_lines, repeated, literal_chars, boolean_ops


def style_counts(root: Node, parser: TreeParser, code: set[int] | frozenset[int],
                 nonblank: set[int]) -> Counter:
    comments, docs, guards, predicates, repeated, strings, bools = syntax_facts(root, parser)
    return Counter(
        comments=len((comments - code) & nonblank),
        docstrings=len(docs & nonblank),
        string_chars=sum(strings[line] for line in code),
        guards=len(guards & code),
        condition_lines=len(predicates & code),
        repeated_predicates=len(repeated & code),
        boolean_ops=sum(bools[line] for line in code),
    )
