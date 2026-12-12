from lens.report import report
from lens.parsers.cpp import CppParser
from lens.parsers.python import PythonParser


def test_python_counts_exception_headers_and_raises_once_per_line():
    source = b"""\
def f():
    try:
        work()
    except* (
        ValueError,
        # skip comment-only lines
        TypeError,
    ) as error:
        raise Error(
            "failed"
        ) from error
    else:
        success()
    finally:
        cleanup()
try: raise ValueError()
except ValueError: pass
"""
    file = PythonParser().parse("test.py", source)
    assert file.exception_lines == {2, 4, 5, 7, 8, 9, 10, 11, 14, 16, 17}
    stats = report((file,))
    assert (stats.exceptions_sloc, stats.exceptions_verbosity) == (11, 11 / 16)
    function = stats.functions[0]
    assert (function.exceptions_sloc, function.exceptions_verbosity) == (9, 9 / 14)


def test_cpp_handles_function_try_blocks_multiline_catches_and_rethrows():
    source = b"""\
void f() try {
    work();
    throw Error(
        42
    );
} catch (
    const Error& e
) {
    recover(e);
    throw;
}
"""
    file = CppParser().parse("test.cpp", source)
    assert file.exception_lines == {1, 3, 4, 5, 6, 7, 8, 10}
    stats = report((file,))
    assert stats.exceptions_verbosity == 8 / 11
    assert stats.functions[0].exceptions_verbosity == 8 / 11
