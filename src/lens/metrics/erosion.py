"""The share of weighted complexity in functions with CC above 10."""

from collections.abc import Iterable
from math import sqrt

from ..repr import Function
from .cc import cc
from .loc import sloc


def erosion(functions: Iterable[Function]) -> float | None:
    total = complex_mass = 0.0
    for function in functions:
        complexity = cc(function)
        mass = complexity * sqrt(sloc(function))
        total += mass
        if complexity > 10:
            complex_mass += mass
    return complex_mass / total if total else None
