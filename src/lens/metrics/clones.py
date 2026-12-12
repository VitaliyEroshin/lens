"""Detect repeated statement trees with consistent identifier renaming."""

from bisect import bisect_left
from collections import defaultdict
from collections.abc import Callable, Collection

from tree_sitter import Node

_REGIONS = {
    "block", "compound_statement", "if_statement", "for_statement",
    "for_range_loop", "while_statement", "do_statement", "try_statement",
    "switch_statement", "match_statement", "with_statement",
}
_BLOCKS = {"block", "compound_statement"}


def structural_clone_lines(
    root: Node,
    code_lines: frozenset[int],
    literals: Collection[str],
    excluded: Callable[[Node], Node | None] | None,
) -> frozenset[int]:
    """Return SLOC covered by within-file, non-overlapping clone occurrences."""
    groups = defaultdict(list)
    sloc = sorted(code_lines)
    pending = [root]
    while pending:
        node = pending.pop()
        if node.type in _REGIONS and node.end_point.row - node.start_point.row >= 2:
            start = bisect_left(sloc, node.start_point.row + 1)
            end_row = node.end_point.row + int(node.end_point.column > 0)
            stop = bisect_left(sloc, end_row + 1)
            if stop - start >= 3:
                tokens = _fingerprint(node, literals, excluded)
                if len(tokens) >= 24:
                    groups[tokens].append((start, stop, node.start_byte, node.end_byte))
        skip = excluded(node) if excluded else None
        pending.extend(child for child in node.named_children if child != skip)

    covered: set[int] = set()
    for spans in groups.values():
        if len(spans) < 2:
            continue
        first_end = min(span[3] for span in spans)
        last_start = max(span[2] for span in spans)
        for start, stop, start_byte, end_byte in spans:
            if end_byte <= last_start or start_byte >= first_end:
                covered.update(sloc[start:stop])
    return frozenset(covered)


def _fingerprint(
    root: Node,
    literals: Collection[str],
    excluded: Callable[[Node], Node | None] | None,
) -> tuple[tuple[str, bytes | int | None], ...]:
    names: dict[bytes, int] = {}
    tokens: list[tuple[str, bytes | int | None]] = [(root.type, None)]
    pending: list[Node | None] = [root]
    while pending:
        node = pending.pop()
        if node is None:
            tokens.append(("block_end", None))
            continue
        syntax = node.type
        if syntax in {"comment", "line_continuation"} or node.start_byte == node.end_byte:
            continue
        if node.child_count and syntax not in literals:
            if syntax in _BLOCKS:
                tokens.append(("block_start", None))
                pending.append(None)
            skip = excluded(node) if excluded else None
            pending.extend(child for child in reversed(node.children) if child != skip)
            continue
        value = node.text
        if syntax == "identifier" and value is not None and not _fixed_name(node):
            tokens.append((syntax, names.setdefault(value, len(names))))
        else:
            tokens.append((syntax, value))
    return tuple(tokens)


def _fixed_name(node: Node) -> bool:
    parent = node.parent
    if parent is None:
        return False
    field = {
        "attribute": "attribute", "call": "function", "call_expression": "function",
        "keyword_argument": "name",
    }.get(parent.type)
    return field is not None and parent.child_by_field_name(field) == node
