from lens.metrics.normalized import FEATURES, normalized_files
from lens.parsers.cpp import CppParser
from lens.parsers.python import PythonParser


def test_replicating_complete_files_preserves_normalized_features():
    parser = PythonParser()
    source = b"""def f(n):
    x = n + 1
    y = abs(x)
    z = x + 2
    if y > 0:
        return x + y
    raise ValueError(n)
"""
    first, copy = (parser.parse(path, source) for path in ("a.py", "b.py"))
    original = normalized_files([first])
    doubled = normalized_files([first, copy])
    assert doubled["file_sloc"] == 2 * original["file_sloc"]
    assert {key: original[key] for key in FEATURES} == {key: doubled[key] for key in FEATURES}
    assert 0 < original["relative_use_distance_p90"] <= 1
    assert original["exception_share"] == 1 / 7
    assert original["unread_local_share"] == 1 / 3


def test_replicating_cpp_files_preserves_normalized_features():
    parser = CppParser()
    source = b"namespace sample {\nint moved() { return 1; }\nint fresh() { return 2; }\n}\n"
    first, copy = (parser.parse(path, source) for path in ("a.cpp", "b.cpp"))
    original, doubled = normalized_files([first]), normalized_files([first, copy])
    assert all(original[key] == doubled[key] for key in FEATURES)
