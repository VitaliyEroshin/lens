"""Distance in source lines from local declarations to reads."""

from bisect import bisect_left
from collections.abc import Iterable
from dataclasses import dataclass
from statistics import mean, median, quantiles

from ..repr import Function


@dataclass(frozen=True)
class UseDistance:
    bindings: int
    mean: float | None
    median: float | None
    p90: float | None


def binding_use_distances(function: Function) -> Iterable[tuple[str, float]]:
    lines = sorted(function.code_lines)
    for local in function.local_reads:
        if local.reads:
            start = bisect_left(lines, local.declaration)
            yield local.name, mean(
                bisect_left(lines, line) - start for line in local.reads
            )


def summarize_distances(distances: Iterable[float]) -> UseDistance:
    samples = list(distances)
    if not samples:
        return UseDistance(0, None, None, None)
    p90 = quantiles(samples, n=10, method="inclusive")[8] if len(samples) > 1 else samples[0]
    return UseDistance(len(samples), mean(samples), median(samples), p90)


def use_distance(functions: Iterable[Function]) -> UseDistance:
    return summarize_distances(
        distance for fn in functions for _, distance in binding_use_distances(fn)
    )


def mean_use_distance(functions: Iterable[Function]) -> float | None:
    distances = [distance for fn in functions for _, distance in binding_use_distances(fn)]
    return mean(distances) if distances else None
