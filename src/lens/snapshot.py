"""Aggregate style measurements for full source files."""

from collections import Counter
from math import log1p
from statistics import mean

from lens.metrics.normalized import STATE_FEATURES
from lens.metrics.style import style_counts

from .report import report

SIZE = "log_sloc"
FEATURES = (
    "mean_function_sloc", "mean_cc", "erosion", "mean_function_code_chars",
    "mean_signature_chars", "indent_density", "p90_use_distance", "exception_share",
    "clone_share", "comment_share", "docstring_share", "string_chars_per_sloc",
    "guard_share", "boolean_operators_per_sloc", "repeated_predicate_share", "single_read_local_share",
)


def snapshot_metrics(sources) -> dict:
    files = []
    counts: Counter = Counter()
    for path, raw, parser in sources:
        file, source, root = parser.parse_with_tree(path, raw)
        files.append(file)
        nonblank = {i for i, line in enumerate(source.split("\n"), 1) if line.strip()}
        counts["nonblank"] += len(nonblank)
        counts.update(style_counts(root, parser, file.code_lines, nonblank))
        for fn in file.functions:
            counts["locals"] += len(fn.local_reads)
            counts["single_read"] += sum(len(local.reads) == 1 for local in fn.local_reads)

    stats = report(tuple(files))
    if not files:
        return {key: None for key in (*FEATURES, *STATE_FEATURES, SIZE)} | {"files": 0, "sloc": 0}

    def average(key):
        return mean(getattr(fn, key) for fn in stats.functions) if stats.functions else None

    def ratio(a, b):
        return counts[a] / counts[b] if counts[b] else None

    return {
        **{key: getattr(stats, key) for key in STATE_FEATURES},
        "files": stats.files, "sloc": stats.sloc, SIZE: log1p(stats.sloc),
        "mean_function_sloc": average("sloc"), "mean_cc": average("cc"), "erosion": stats.erosion,
        "mean_function_code_chars": stats.mean_function_code_chars, "mean_signature_chars": stats.mean_signature_chars,
        "indent_density": stats.indent_density, "p90_use_distance": stats.p90_use_distance,
        "exception_share": stats.exceptions_verbosity, "clone_share": stats.structural_clone_fraction,
        "comment_share": ratio("comments", "nonblank"), "docstring_share": ratio("docstrings", "nonblank"),
        "string_chars_per_sloc": counts["string_chars"] / stats.sloc if stats.sloc else None,
        "guard_share": counts["guards"] / stats.sloc if stats.sloc else None,
        "boolean_operators_per_sloc": counts["boolean_ops"] / stats.sloc if stats.sloc else None,
        "repeated_predicate_share": ratio("repeated_predicates", "condition_lines"),
        "single_read_local_share": ratio("single_read", "locals"),
    }
