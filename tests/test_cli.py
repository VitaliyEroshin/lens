import subprocess
import sys
from pathlib import Path

import pytest
import yaml


def run_lens(path: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-c", "from lens.cli import main; main()", str(path)],
        capture_output=True,
        text=True,
        check=False,
    )


def test_mixed_snapshot(fixtures: Path):
    result = run_lens(fixtures / "mixed")

    assert result.returncode == 0, result.stderr
    assert result.stderr == ""
    assert yaml.safe_load(result.stdout) == {
        "files": 2,
        "loc": 8,
        "sloc": 7,
        "erosion": 0.0,
        "expression_wrap_score": 0,
        "indent_density": 8 / 7,
        "mean_use_distance": 3.5,
        "median_use_distance": 3.5,
        "p90_use_distance": 3.5,
        "use_distance_bindings": 1,
        "structural_clone_sloc": 0,
        "unreachable_functions": None,
        "unreachable_sloc": None,
        "unreachable_fraction": None,
        "structural_clone_fraction": 0.0,
        "exceptions_sloc": 0,
        "exceptions_verbosity": 0.0,
        "mean_function_code_chars": 59,
        "mean_signature_chars": 28.5,
        "mean_function_body_chars": 30.5,
        "live_variable_pressure": 4 / 7,
        "branch_state_pressure": 1.0,
        "functions": [
            {
                "file": "countdown.py",
                "name": "countdown",
                "start": 2,
                "end": 7,
                "sloc": 6,
                "cc": 2,
                "loops": 1,
                "loop_depth": 1,
                "indent_density": 7 / 6,
                "mean_use_distance": 3.5,
                "median_use_distance": 3.5,
                "p90_use_distance": 3.5,
                "use_distance_bindings": 1,
                "exceptions_sloc": 0,
                "exceptions_verbosity": 0.0,
                "code_chars": 64,
                "signature_chars": 24,
                "body_chars": 40,
                "live_variable_pressure": 4 / 6,
                "branch_state_pressure": 1.0,
            },
            {
                "file": "milliseconds.hpp",
                "name": "milliseconds",
                "start": 1,
                "end": 1,
                "sloc": 1,
                "cc": 1,
                "loops": 0,
                "loop_depth": 0,
                "indent_density": 1.0,
                "mean_use_distance": None,
                "median_use_distance": None,
                "p90_use_distance": None,
                "use_distance_bindings": 0,
                "exceptions_sloc": 0,
                "exceptions_verbosity": 0.0,
                "code_chars": 54,
                "signature_chars": 33,
                "body_chars": 21,
                "live_variable_pressure": 0.0,
                "branch_state_pressure": None,
            },
        ],
    }


def test_snapshot_style_accepts_mixed_language_directory(fixtures: Path):
    result = subprocess.run(
        [sys.executable, "-c", "from lens.cli import main; main()",
         "--snapshot-style", str(fixtures / "mixed")],
        capture_output=True, text=True, check=True,
    )
    values = yaml.safe_load(result.stdout)
    assert values["files"] == 2
    assert values["sloc"] == 7
    assert values["mean_signature_chars"] == 28.5
    assert values["comment_share"] == 1 / 8


def test_empty_snapshot(tmp_path: Path):
    result = run_lens(tmp_path)
    assert result.returncode == 0, result.stderr
    assert yaml.safe_load(result.stdout) == {
        "files": 0,
        "loc": 0,
        "sloc": 0,
        "erosion": None,
        "expression_wrap_score": 0,
        "indent_density": None,
        "mean_use_distance": None,
        "median_use_distance": None,
        "p90_use_distance": None,
        "use_distance_bindings": 0,
        "structural_clone_sloc": 0,
        "unreachable_functions": None,
        "unreachable_sloc": None,
        "unreachable_fraction": None,
        "structural_clone_fraction": None,
        "exceptions_sloc": 0,
        "exceptions_verbosity": None,
        "mean_function_code_chars": None,
        "mean_signature_chars": None,
        "mean_function_body_chars": None,
        "live_variable_pressure": None,
        "branch_state_pressure": None,
        "functions": [],
    }


def test_snapshot_sums_expression_wraps_across_languages(tmp_path: Path):
    (tmp_path / "wrapped.py").write_text("value = (\n    1 + 2\n)\n")
    (tmp_path / "wrapped.cpp").write_text("int value = 1\n    + 2;\n")

    result = run_lens(tmp_path)

    assert result.returncode == 0, result.stderr
    assert yaml.safe_load(result.stdout)["expression_wrap_score"] == 3


@pytest.mark.parametrize(
    ("name", "source", "status", "message"),
    [
        (
            "missing.py",
            None,
            2,
            "expected a supported source file or directory",
        ),
        (
            "readme.txt",
            "text",
            2,
            "expected a supported source file or directory",
        ),
        ("invalid.py", "def (", 1, "invalid.py: Python parse error"),
    ],
)
def test_invalid_input(
    tmp_path: Path, name: str, source: str | None, status: int, message: str
):
    path = tmp_path / name
    if source is not None:
        path.write_text(source)
    result = run_lens(path)
    assert result.returncode == status
    assert result.stdout == ""
    assert message in result.stderr
