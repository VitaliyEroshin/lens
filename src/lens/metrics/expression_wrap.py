"""Count distinct lines that continue an expression."""

from ..repr import SourceFile


def expression_wrap_score(file: SourceFile) -> int:
    return len(file.expression_continuation_lines)
