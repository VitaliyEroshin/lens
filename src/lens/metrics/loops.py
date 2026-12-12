"""Count loops and their maximum lexical nesting depth."""

from ..repr import Function, Kind


def loops(function: Function) -> tuple[int, int]:
    pending = [(function.body, 0)]
    count = max_depth = 0
    while pending:
        node, depth = pending.pop()
        if node.kind == Kind.LOOP:
            count += 1
            depth += 1
            max_depth = max(max_depth, depth)
        pending.extend((child, depth) for child in node.children)
    return count, max_depth
