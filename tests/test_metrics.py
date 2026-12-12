import pytest

from lens.metrics.cc import cc
from lens.metrics.erosion import erosion
from lens.metrics.loc import loc, sloc
from lens.metrics.loops import loops
from lens.repr import Code, Function, Kind, SourceFile


def function(decisions: int, code_lines: int) -> Function:
    branches = tuple(
        Code(Kind.IF, line, 1, decision=True)
        for line in range(1, decisions + 1)
    )
    return Function(
        "sample",
        1,
        code_lines,
        frozenset(range(1, code_lines + 1)),
        Code(Kind.BLOCK, 1, 1, branches),
    )


def test_physical_and_source_lines():
    fn = function(decisions=0, code_lines=2)
    files = (
        SourceFile("a.py", "python", 5, frozenset({1, 2, 4}), (fn,)),
        SourceFile("b.cpp", "cpp", 3, frozenset(), ()),
    )
    assert loc(files) == 8
    assert loc(()) == 0
    assert [sloc(file) for file in files] == [3, 0]
    assert sloc(fn) == 2


def test_complexity_and_nesting_use_distinct_facts():
    inner = Code(Kind.LOOP, 3, 1, decision=True)
    wrapper = Code(Kind.BLOCK, 2, 1, (inner,))
    unconditional = Code(Kind.LOOP, 1, 1, (wrapper,))
    sibling = Code(Kind.LOOP, 4, 1, decision=True)
    body = Code(Kind.BLOCK, 1, 1, (unconditional, sibling))
    fn = Function("sample", 1, 4, frozenset({1, 2, 3, 4}), body)

    assert cc(fn) == 3
    assert loops(fn) == (3, 2)


def test_erosion_weights_complexity_and_lines_with_strict_threshold():
    low = function(decisions=9, code_lines=16)
    high = function(decisions=10, code_lines=25)

    assert cc(low) == 10
    assert cc(high) == 11
    assert erosion(iter((low, high))) == pytest.approx(55 / 95)
    assert erosion((low,)) == 0
    assert erosion((high,)) == 1


def test_erosion_without_function_mass():
    assert erosion(()) is None
