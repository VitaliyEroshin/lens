from lens.metrics.expression_wrap import expression_wrap_score
from lens.parsers.cpp import CppParser
from lens.parsers.python import PythonParser


def test_python_counts_continuations_once():
    source = b'''\
def adjust(
    total, offset
):
    note = """description
    with a second line"""
    return format_value(
        (total
         + offset),
        # Keep the unit explicit.
        note
    )
'''
    file = PythonParser().parse("adjust.py", source)
    assert file.expression_continuation_lines == {7, 8, 10, 11}
    assert expression_wrap_score(file) == 4


def test_cpp_excludes_statement_blocks_and_raw_string_content():
    source = b"""\
int adjust(
    int total, int offset
) {
    auto label = R"(first line
    second line
    )";
    return format_value(
        [] {
            return 1;
        },
        total
        + offset,
        label
    );
}
"""
    file = CppParser().parse("adjust.cpp", source)
    assert file.expression_continuation_lines == {8, 10, 11, 12, 13, 14}
    assert expression_wrap_score(file) == 6


def test_unwrapped_expressions_have_zero_score():
    file = PythonParser().parse(
        "adjust.py", b"def adjust(total, offset):\n    return total + offset\n"
    )
    assert expression_wrap_score(file) == 0
