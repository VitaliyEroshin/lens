"""Command-line interface for Lens."""

import argparse
from dataclasses import asdict
from pathlib import Path

import yaml

from lens.metrics.normalized import normalized_files
from lens.parsers.cpp import CppParser
from lens.parsers.python import PythonParser
from lens.parsers.tree import TreeParser
from lens.read_src import read_src, source_paths

from .report import report
from .snapshot import snapshot_metrics


def main() -> None:
    cli = argparse.ArgumentParser(description="Measure one code snapshot.")
    cli.add_argument("path", type=Path, help="Source file or directory")
    mode = cli.add_mutually_exclusive_group()
    mode.add_argument("--snapshot-style", action="store_true", help="report aggregate whole-code style metrics")
    mode.add_argument("--normalized-style", action="store_true", help="report size-normalized function metrics")
    args = cli.parse_args()
    path = args.path
    cpp = CppParser()
    parsers: dict[str, TreeParser] = {".py": PythonParser()}
    for suffix in (".cc", ".cpp", ".cxx", ".h", ".hh", ".hpp", ".hxx"):
        parsers[suffix] = cpp
    if not path.is_dir() and not (path.is_file() and path.suffix in parsers):
        cli.error("expected a supported source file or directory")
    try:
        if args.snapshot_style:
            values = snapshot_metrics((relative, file.read_bytes(), parser)
                                      for relative, file, parser in source_paths(path, parsers))
        elif args.normalized_style:
            values = normalized_files(read_src(path, parsers))
        else:
            values = asdict(report(read_src(path, parsers)))
    except (OSError, UnicodeError, SyntaxError, ValueError) as error:
        cli.exit(1, f"lens: {error}\n")
    print(yaml.safe_dump(values, sort_keys=False), end="")


if __name__ == "__main__":
    main()
