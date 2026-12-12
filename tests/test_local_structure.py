from lens.metrics.indent_density import indent_density
from lens.metrics.use_distance import mean_use_distance
from lens.parsers.cpp import CppParser
from lens.parsers.python import PythonParser
from lens.repr import LocalReads


def test_python_distance_ignores_non_code_lines_and_comprehension_targets():
    source = b"""\
def collect(limit):
    original = 4
    # The comment is outside the distance.
    local = original
    if limit:
        local += original
    values = [original for original in range(local)]
    return original + local
"""
    functions = PythonParser().parse("collect.py", source).functions
    assert functions[0].local_reads == (
        LocalReads("local", 4, (6, 7, 8)),
        LocalReads("original", 2, (4, 6, 8)),
        LocalReads("values", 7, ()),
    )
    assert mean_use_distance(functions) == 3.0
    assert indent_density(functions) == 1.0


def test_cpp_distance_resolves_shadowing_and_excludes_plain_writes():
    source = b"""\
int measure(bool choose) {
    int value = 1;
    if (choose) {
        int value = 2;
        value = 3;
        use(value);
    }
    if (choose)
        use(value);
    return value;
}
"""
    functions = CppParser().parse("measure.cpp", source).functions
    assert functions[0].local_reads == (
        LocalReads("value", 2, (9, 10)),
        LocalReads("value", 4, (6,)),
    )
    assert mean_use_distance(functions) == 4.75
    assert indent_density(functions) == 13 / 11


def test_expression_wrapping_does_not_increase_structural_depth():
    source = b"def size(items):\n    return len(\n        items\n    )\n"
    functions = PythonParser().parse("size.py", source).functions
    assert indent_density(functions) == 3 / 4
    assert mean_use_distance(functions) is None
