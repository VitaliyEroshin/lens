"""Assemble the metrics printed by the Lens CLI."""

from dataclasses import dataclass
from statistics import mean

from lens.metrics.cc import cc
from lens.metrics.erosion import erosion
from lens.metrics.expression_wrap import expression_wrap_score
from lens.metrics.indent_density import indent_density
from lens.metrics.loc import loc, sloc
from lens.metrics.loops import loops
from lens.metrics.pressure import Pressure, pressure
from lens.metrics.use_distance import use_distance
from lens.repr import SourceFile


@dataclass(frozen=True)
class FunctionMetrics:
    file: str
    name: str
    start: int
    end: int
    sloc: int
    cc: int
    loops: int
    loop_depth: int
    indent_density: float | None = None
    mean_use_distance: float | None = None
    median_use_distance: float | None = None
    p90_use_distance: float | None = None
    use_distance_bindings: int = 0
    exceptions_sloc: int = 0
    exceptions_verbosity: float | None = None
    code_chars: int = 0
    signature_chars: int = 0
    body_chars: int = 0
    live_variable_pressure: float | None = None
    branch_state_pressure: float | None = None


@dataclass(frozen=True)
class Metrics:
    files: int
    loc: int
    sloc: int
    erosion: float | None
    functions: tuple[FunctionMetrics, ...]
    expression_wrap_score: int = 0
    indent_density: float | None = None
    mean_use_distance: float | None = None
    median_use_distance: float | None = None
    p90_use_distance: float | None = None
    use_distance_bindings: int = 0
    unreachable_functions: int | None = None
    unreachable_sloc: int | None = None
    unreachable_fraction: float | None = None
    structural_clone_sloc: int = 0
    structural_clone_fraction: float | None = None
    exceptions_sloc: int = 0
    exceptions_verbosity: float | None = None
    mean_function_code_chars: float | None = None
    mean_signature_chars: float | None = None
    mean_function_body_chars: float | None = None
    live_variable_pressure: float | None = None
    branch_state_pressure: float | None = None


def report(files: tuple[SourceFile, ...]) -> Metrics:
    functions = tuple(fn for file in files for fn in file.functions)
    source_lines = sum(sloc(file) for file in files)
    unused = files[0].unreachable_definitions if len(files) == 1 else None
    unreachable = None
    if unused is not None:
        unreachable = sum(len(files[0].code_lines.intersection(span)) for span in unused)
    clones = sum(len(file.clone_lines) for file in files)
    exceptions = sum(len(file.exception_lines) for file in files)
    distance = use_distance(functions)
    measured, totals = _functions(files)
    return Metrics(
        files=len(files),
        loc=loc(files),
        sloc=source_lines,
        erosion=erosion(functions),
        functions=measured,
        expression_wrap_score=sum(
            expression_wrap_score(file) for file in files
        ),
        indent_density=indent_density(functions),
        mean_use_distance=distance.mean,
        median_use_distance=distance.median,
        p90_use_distance=distance.p90,
        use_distance_bindings=distance.bindings,
        unreachable_functions=len(unused) if unused is not None else None,
        unreachable_sloc=unreachable,
        unreachable_fraction=unreachable / source_lines if unreachable is not None and source_lines else None,
        structural_clone_sloc=clones,
        structural_clone_fraction=clones / source_lines if source_lines else None,
        exceptions_sloc=exceptions,
        exceptions_verbosity=exceptions / source_lines if source_lines else None,
        mean_function_code_chars=mean(fn.code_chars for fn in functions) if functions else None,
        mean_signature_chars=mean(fn.signature_chars for fn in functions) if functions else None,
        mean_function_body_chars=mean(fn.body_chars for fn in functions) if functions else None,
        live_variable_pressure=totals.live_variable_pressure,
        branch_state_pressure=totals.branch_state_pressure,
    )


def _functions(files: tuple[SourceFile, ...]) -> tuple[tuple[FunctionMetrics, ...], Pressure]:
    measured = []
    totals = Pressure()
    for file in files:
        for fn in file.functions:
            state = pressure(fn)
            totals.add(state)
            distance = use_distance((fn,))
            exceptions = len(file.exception_lines.intersection(fn.code_lines))
            metrics = FunctionMetrics(
                file.path,
                fn.name,
                fn.start,
                fn.end,
                sloc(fn),
                cc(fn),
                *loops(fn),
                indent_density=indent_density((fn,)),
                mean_use_distance=distance.mean,
                median_use_distance=distance.median,
                p90_use_distance=distance.p90,
                use_distance_bindings=distance.bindings,
                exceptions_sloc=exceptions,
                exceptions_verbosity=exceptions / len(fn.code_lines) if fn.code_lines else None,
                code_chars=fn.code_chars,
                signature_chars=fn.signature_chars,
                body_chars=fn.body_chars,
                live_variable_pressure=state.live_variable_pressure,
                branch_state_pressure=state.branch_state_pressure,
            )
            measured.append(metrics)
    return tuple(measured), totals
