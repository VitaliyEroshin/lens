"""Estimate cyclomatic complexity from parser-detected decisions."""

from ..repr import Function


def cc(function: Function) -> int:
    return 1 + sum(node.decision for node in function.body.walk())
