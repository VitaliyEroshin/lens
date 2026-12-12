"""Estimate unused top-level function definitions in a standalone Python script."""

import ast
from collections.abc import Iterable

Definition = ast.FunctionDef | ast.AsyncFunctionDef


def _reads(nodes: Iterable[ast.AST]) -> set[str]:
    return {
        node.id
        for root in nodes
        for node in ast.walk(root)
        if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load)
    }


def _main_guard(node: ast.stmt) -> bool:
    if not isinstance(node, ast.If):
        return False
    match node.test:
        case ast.Compare(left=ast.Name(id="__name__"), ops=[ast.Eq()],
                         comparators=[ast.Constant(value="__main__")]):
            return True
    return False


def _expand(roots: set[str], bound: dict[str, Definition]) -> set[Definition]:
    pending = list(roots)
    live = set()
    while pending:
        target = bound.get(pending.pop())
        if target is not None and target not in live:
            live.add(target)
            pending.extend(_reads(target.body))
    return live


def unreachable_definitions(source: str) -> tuple[range, ...] | None:
    """Return line ranges of unused definitions, or None without a script entry point.

    Name reads include callbacks and nested scopes. Dynamic lookups and external
    callers are invisible, and local names can keep unrelated functions live.
    """
    if "__main__" not in source:
        return None
    try:
        module = ast.parse(source)
    except (SyntaxError, RecursionError, ValueError):
        return None
    if not any(map(_main_guard, module.body)):
        return None

    definitions: list[Definition] = []
    bound: dict[str, Definition] = {}
    live: set[Definition] = set()
    roots: set[str] = set()
    for node in module.body:
        if isinstance(node, Definition):
            definitions.append(node)
            defaults = [*node.args.defaults, *node.args.kw_defaults]
            # Registration and default evaluation can have observable effects.
            if node.decorator_list or any(
                d is not None and not isinstance(d, ast.Constant) for d in defaults
            ):
                live.add(node)
                roots.update(_reads(node.body))
            reads = _reads([node.args, *node.decorator_list])
            if node.returns:
                reads.update(_reads([node.returns]))
        elif (isinstance(node, ast.If) and isinstance(node.test, ast.BoolOp)
              and isinstance(node.test.op, ast.And)
              and any(isinstance(v, ast.Constant) and v.value is False for v in node.test.values)):
            # An explicitly disabled entry point cannot invoke the old handler.
            reads = _reads([node.test, *node.orelse])
        else:
            reads = _reads([node])
        # Calls before redefinition can use earlier bindings, even indirectly.
        live.update(_expand(reads, bound))
        roots.update(reads)
        if isinstance(node, Definition):
            bound[node.name] = node

    live.update(_expand(roots, bound))
    return tuple(
        range(node.lineno, node.end_lineno + 1)
        for node in definitions if node not in live
    )
