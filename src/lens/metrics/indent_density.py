"""Mean structural nesting depth of function source lines."""

from bisect import bisect_left
from collections.abc import Iterable

from ..repr import Function


def indent_density(functions: Iterable[Function]) -> float | None:
    depth = count = 0
    for function in functions:
        lines = sorted(function.code_lines)
        count += len(lines)
        depth += sum(
            bisect_left(lines, region.stop) - bisect_left(lines, region.start)
            for region in function.indent_regions
        )
    return depth / count if count else None
