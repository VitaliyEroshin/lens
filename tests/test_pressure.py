import subprocess
import sys

import pytest
import yaml

from lens.metrics.pressure import pressure
from lens.parsers.cpp import CppParser
from lens.parsers.python import PythonParser


@pytest.mark.parametrize(("parser", "path", "source", "lines"), [
    (PythonParser(), "f.py", b"""def f(n):
    x = n
    # excluded
    y = x + 1
    if y:
        return x
    return 0
""", 6),
    (CppParser(), "f.cpp", b"""int f(int n) {
    int x = n;
    // excluded
    int y = x + 1;
    if (y)
        return x;
    return 0;
}
""", 7),
])
def test_last_read_on_branch_line_does_not_cross_branch(parser, path, source, lines):
    fn, = parser.parse(path, source).functions
    state = pressure(fn)
    assert state.live_variable_pressure == 4 / lines
    assert state.branch_state_pressure == 1


def test_same_line_read_and_unused_binding_have_zero_pressure():
    fn, = PythonParser().parse("f.py", b"def f():\n    x = 1; y = x\n").functions
    state = pressure(fn)
    assert state.live_variable_pressure == 0
    assert state.branch_state_pressure is None


def test_cli_modes_agree_on_pooled_function_state(fixtures):
    for option in ([], ["--normalized-style"], ["--snapshot-style"]):
        result = subprocess.run(
            [sys.executable, "-B", "-m", "lens.cli", *option, str(fixtures / "mixed")],
            capture_output=True, text=True, check=True,
        )
        values = yaml.safe_load(result.stdout)
        assert values["mean_function_body_chars"] == 30.5
        assert values["live_variable_pressure"] == 4 / 7
        assert values["branch_state_pressure"] == 1
