"""Lexical overlap of local lifetimes, pooled over lines and branch sites."""

from bisect import bisect_left, bisect_right
from dataclasses import dataclass

from ..repr import Function, Kind


@dataclass
class Pressure:
    lines: int = 0
    live_lines: int = 0
    branches: int = 0
    live_branches: int = 0

    @property
    def live_variable_pressure(self) -> float | None:
        return self.live_lines / self.lines if self.lines else None

    @property
    def branch_state_pressure(self) -> float | None:
        return self.live_branches / self.branches if self.branches else None

    def add(self, other: "Pressure") -> None:
        self.lines += other.lines
        self.live_lines += other.live_lines
        self.branches += other.branches
        self.live_branches += other.live_branches


def pressure(function: Function) -> Pressure:
    lines = sorted(function.code_lines)
    branches = sorted(
        node.line for node in function.body.walk() if node.kind in (Kind.IF, Kind.LOOP)
    )
    result = Pressure(lines=len(lines), branches=len(branches))
    for local in function.local_reads:
        if not local.reads:
            continue
        start, stop = local.declaration, max(local.reads)
        if stop <= start:
            continue
        # After each line in [start, stop), and strictly across each branch.
        result.live_lines += bisect_left(lines, stop) - bisect_left(lines, start)
        result.live_branches += bisect_left(branches, stop) - bisect_right(branches, start)
    return result
