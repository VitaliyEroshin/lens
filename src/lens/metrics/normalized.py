"""Function metrics normalized by code size or the relevant population."""

from collections import Counter
from math import ceil

from ..repr import Kind
from .cc import cc
from .pressure import Pressure, pressure
from .use_distance import binding_use_distances

BASE_FEATURES = (
    "signature_char_share", "decision_density", "call_density", "exit_density",
    "exception_share", "complex_function_share", "unread_local_share",
    "single_read_local_share", "relative_use_distance_p90",
)
STATE_FEATURES = ("mean_function_body_chars", "live_variable_pressure", "branch_state_pressure")
FEATURES = BASE_FEATURES + STATE_FEATURES
EXITS = {Kind.RETURN, Kind.RAISE, Kind.BREAK, Kind.CONTINUE}


def metrics(files_and_functions) -> dict:
    counts: Counter = Counter()
    totals = Pressure()
    relative_distances = []
    for file, functions in files_and_functions:
        covered = {line for fn in functions for line in fn.code_lines}
        counts["sloc"] += len(covered)
        counts["exceptions"] += len(covered & file.exception_lines)
        for fn in functions:
            totals.add(pressure(fn))
            counts["functions"] += 1
            counts["body_chars"] += fn.body_chars
            counts["chars"] += fn.code_chars
            counts["signature_chars"] += fn.signature_chars
            decisions = cc(fn) - 1
            counts["decisions"] += decisions
            counts["complex"] += decisions >= 10
            for node in fn.body.walk():
                counts["calls"] += node.kind == Kind.CALL
                counts["exits"] += node.kind in EXITS
            for local in fn.local_reads:
                counts["locals"] += 1
                counts["unread"] += not local.reads
                counts["single_read"] += len(local.reads) == 1
            span = max(len(fn.code_lines) - 1, 1)
            relative_distances.extend(distance / span for _, distance in binding_use_distances(fn))

    def ratio(a, b):
        return counts[a] / counts[b] if counts[b] else None

    relative_distances.sort()
    p90 = relative_distances[ceil(0.9 * len(relative_distances)) - 1] if relative_distances else None
    return {
        "function_sloc": counts["sloc"], "functions": counts["functions"],
        "signature_char_share": ratio("signature_chars", "chars"),
        "decision_density": ratio("decisions", "sloc"), "call_density": ratio("calls", "sloc"),
        "exit_density": ratio("exits", "sloc"), "exception_share": ratio("exceptions", "sloc"),
        "complex_function_share": ratio("complex", "functions"),
        "unread_local_share": ratio("unread", "locals"),
        "single_read_local_share": ratio("single_read", "locals"),
        "relative_use_distance_p90": p90,
        "mean_function_body_chars": ratio("body_chars", "functions"),
        "live_variable_pressure": totals.live_variable_pressure,
        "branch_state_pressure": totals.branch_state_pressure,
    }


def normalized_files(files):
    files = tuple(files)
    result = metrics((file, file.functions) for file in files)
    result["file_sloc"] = sum(len(file.code_lines) for file in files)
    return result
