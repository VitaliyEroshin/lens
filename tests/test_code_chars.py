from lens.parsers.cpp import CppParser
from lens.parsers.python import PythonParser


def test_python_counts_unicode_and_excludes_docstrings_and_nested_functions():
    source = '''\
@trace
def f(x: str = "é #") -> str:
    """Ignored prose."""
    def inner():
        return 42
    return x  # ignored comment
'''
    outer, inner = PythonParser().parse("test.py", source.encode()).functions
    signature = 'deff(x:str="é#")->str'
    assert outer.signature_chars == len(signature)
    assert outer.code_chars == len(signature + ":returnx")
    assert inner.signature_chars == len("definner()")
    assert inner.code_chars == len("definner():return42")


def test_cpp_excludes_comments_and_keeps_qualifiers_but_stops_before_initializers():
    source = b"""\
struct C {
    int x;
    C(int value /* unit */ = 0) noexcept : x(value) {}
    auto read() const -> int { return x; }
};
"""
    constructor, reader = CppParser().parse("test.cpp", source).functions
    assert constructor.signature_chars == len("C(intvalue=0)noexcept")
    assert constructor.code_chars == len("C(intvalue=0)noexcept:x(value){}")
    assert reader.signature_chars == len("autoread()const->int")
    assert reader.code_chars == len("autoread()const->int{returnx;}")
