from pathlib import Path

import pytest

from lens.metrics.cc import cc
from lens.metrics.loops import loops
from lens.parsers.python import PythonParser
from lens.repr import Kind


def test_function_body(fixtures: Path):
    path = fixtures / "python/rows.py"
    (function,) = PythonParser().parse(path.name, path.read_bytes()).functions
    nodes = tuple(function.body.walk())

    assert loops(function) == (4, 2)
    assert cc(function) == 8
    assert [node.name for node in function.parameters] == ["rows", "enabled"]
    assert {node.name for node in nodes if node.kind == Kind.BIND} == {
        "_",
        "errors",
        "head",
        "row",
        "values",
        "error",
        "x",
        "y",
    }
    attempt = next(node for node in nodes if node.kind == Kind.TRY)
    assert [node.role for node in attempt.children] == [
        "body",
        None,
        "else",
        "finally",
    ]
    handler = next(
        node for node in attempt.children if node.kind == Kind.HANDLER
    )
    (else_block,) = (node for node in attempt.children if node.role == "else")
    assert [node.kind for node in else_block.children] == [Kind.CALL]
    assert [node.name for node in handler.walk() if node.kind == Kind.CALL] == [
        "errors.append",
        "str",
    ]
    append = next(node for node in nodes if node.name == "values.append")
    assert (append.line, append.column) == (10, 17)
    assert [node.name for node in append.children] == ["int"]


def test_nested_scopes_keep_their_own_decisions_and_calls(fixtures: Path):
    path = fixtures / "python/nested.py"
    methods = PythonParser().parse(path.name, path.read_bytes()).functions
    assert [fn.name for fn in methods] == [
        "Registry.Bucket.collect",
        "Registry.Bucket.collect.append_labels",
    ]
    assert [cc(fn) for fn in methods] == [1, 2]
    assert [loops(fn) for fn in methods] == [(0, 0), (1, 1)]
    outer, inner = methods
    assert inner.code_lines.isdisjoint(outer.code_lines)
    assert outer.start < inner.start < inner.end < outer.end
    assert [
        [node.name for node in fn.body.walk() if node.kind == Kind.CALL]
        for fn in methods
    ] == [["append_labels", "list", "map"], ["result.append", "label.upper"]]


def test_source_lines_with_docstrings_and_declared_encoding():
    source = (
        "# coding: latin-1\r\n"
        '"""Module docstring."""\r\n'
        "\r\n"
        "def caf\xe9():\r\n"
        '    """Function docstring."""\r\n'
        "    # comment\r\n"
        '    return "caf\xe9"'
    ).encode("latin-1")
    file = PythonParser().parse("encoded.py", source)
    (fn,) = file.functions
    assert file.loc == 7
    assert file.code_lines == {4, 7}
    assert (fn.name, fn.start, fn.end, fn.code_lines) == (
        "caf\xe9",
        4,
        7,
        frozenset({4, 7}),
    )


def test_invalid_python_reports_the_relative_path():
    with pytest.raises(ValueError, match=r"pkg/broken\.py: Python parse error"):
        PythonParser().parse("pkg/broken.py", b"def broken(:\n")


def test_docstring_with_comments_between_literals():
    source = (
        b'def run():\n    ("First " # comment\n     "second.")\n    return 1\n'
    )
    file = PythonParser().parse("doc.py", source)
    assert file.code_lines == {1, 4}


@pytest.mark.parametrize(
    ("operator", "complexity"), [(b" and ", 1500), (b" + ", 1)]
)
def test_long_operator_chain_preserves_complexity(
    operator: bytes, complexity: int
):
    terms = operator.join([b"value"] * 1500)
    source = b"def run(value):\n    return " + terms + b"\n"
    (function,) = PythonParser().parse("chain.py", source).functions
    assert cc(function) == complexity
    assert loops(function) == (0, 0)


def test_deep_method_chain_preserves_all_calls():
    source = b"def run(obj):\n    return obj" + b".step()" * 1200 + b"\n"
    (function,) = PythonParser().parse("chain.py", source).functions
    calls = [node for node in function.body.walk() if node.kind == Kind.CALL]
    assert len(calls) == 1200
    assert calls[-1].name == "obj.step"
