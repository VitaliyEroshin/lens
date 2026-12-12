from lens.metrics.use_distance import summarize_distances
from lens.parsers.cpp import CppParser
from lens.parsers.python import PythonParser


def test_python_clone_allows_consistent_identifier_renaming():
    source = b"""\
def first(value, limit):
    if value > limit and value != 8:
        result = validate(value + limit)
        return result * result
def second(item, bound):
    if item > bound and item != 8:
        total = validate(item + bound)
        return total * total
"""
    parser = PythonParser()
    assert parser.parse("test.py", source).clone_lines == {2, 3, 4, 6, 7, 8}
    for changed in (
        source.replace(b"item != 8", b"item != 9"),
        source.replace(b"item > bound", b"item < bound"),
        source.replace(b"validate(item", b"convert(item"),
        source.replace(b"total * total", b"total * item"),
    ):
        assert not parser.parse("test.py", changed).clone_lines


def test_cpp_clone_counts_both_occurrences():
    source = b"""\
int first(int value, int limit) {
    if (value > limit && value != 8) {
        int result = validate(value + limit);
        return result * result;
    }
    return 0;
}
int second(int item, int bound) {
    if (item > bound && item != 8) {
        int total = validate(item + bound);
        return total * total;
    }
    return 0;
}
"""
    parser = CppParser()
    assert parser.parse("test.cpp", source).clone_lines == set(range(1, 15))
    assert not parser.parse("test.cpp", source.replace(b"item != 8", b"item != 9")).clone_lines


def test_use_distance_quantiles_include_single_binding():
    assert summarize_distances([]).p90 is None
    assert summarize_distances([4]).p90 == 4
    summary = summarize_distances([10, 0, 0, 0, 0])
    assert (summary.bindings, summary.mean, summary.median, summary.p90) == (5, 2, 0, 6)
