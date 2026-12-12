from pathlib import Path

import pytest

from lens.metrics.cc import cc
from lens.metrics.loops import loops
from lens.parsers.cpp import CppParser
from lens.repr import Kind


def test_function_body(fixtures: Path):
    path = fixtures / "cpp/records.cpp"
    (function,) = CppParser().parse(path.name, path.read_bytes()).functions
    nodes = tuple(function.body.walk())

    assert loops(function) == (2, 2)
    assert cc(function) == 4
    assert [node.name for node in function.parameters] == ["items"]
    assert {node.name for node in nodes if node.kind == Kind.DECLARE} == {
        "first",
        "second",
        "count",
        "limit",
        "item",
        "error",
    }
    handler = next(node for node in nodes if node.kind == Kind.HANDLER)
    assert [node.name for node in handler.walk() if node.kind == Kind.CALL] == [
        "log"
    ]
    conditional = next(node for node in nodes if node.kind == Kind.IF)
    assert [node.role for node in conditional.children] == [
        "condition",
        "consequence",
    ]
    assert any(node.kind == Kind.TRY for node in function.body.children)
    assert [
        node.name for node in conditional.walk() if node.kind == Kind.CALL
    ] == ["valid", "save", "clean"]


def test_methods_keep_namespace_and_nested_type_names(fixtures: Path):
    path = fixtures / "cpp/record.cpp"
    methods = CppParser().parse(path.name, path.read_bytes()).functions
    assert [fn.name for fn in methods] == [
        "project::Record::Nested::run",
        "project::Record::restore",
    ]
    assert [
        [node.name for node in fn.body.walk() if node.kind == Kind.CALL]
        for fn in methods
    ] == [["this->work"], ["open"]]


def test_switch_cases_and_short_circuit(fixtures: Path):
    path = fixtures / "cpp/access.cpp"
    (function,) = CppParser().parse(path.name, path.read_bytes()).functions
    assert cc(function) == 4
    assert loops(function) == (0, 0)


def test_invalid_cpp_reports_the_relative_path():
    with pytest.raises(ValueError, match=r"pkg/broken\.cpp: C\+\+ parse error"):
        CppParser().parse("pkg/broken.cpp", b"void broken( {")


def test_constructor_counts_decisions_in_initializer_lists():
    source = b"""
    struct Record {
        int value;
        Record(int v) : value(v ? 1 : 0) {}
        Record(double v) try : value(v ? 1 : 0) {} catch (...) { throw; }
    };
    """
    plain, with_handler = CppParser().parse("record.cpp", source).functions
    assert cc(plain) == 2
    assert cc(with_handler) == 3


def test_long_binary_chain_preserves_complexity():
    terms = b" && ".join([b"value"] * 1500)
    source = b"bool run(bool value) { return " + terms + b"; }"
    (function,) = CppParser().parse("chain.cpp", source).functions
    assert cc(function) == 1500
    assert loops(function) == (0, 0)


def test_deep_method_chain_preserves_all_calls():
    source = b"auto run(X obj) { return obj" + b".step()" * 1200 + b"; }"
    (function,) = CppParser().parse("chain.cpp", source).functions
    calls = [node for node in function.body.walk() if node.kind == Kind.CALL]
    assert len(calls) == 1200
    assert calls[-1].name == "obj.step"
