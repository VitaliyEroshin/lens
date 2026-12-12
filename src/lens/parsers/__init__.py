"""Source parser interface."""

from typing import Protocol

from ..repr import SourceFile


class Parser(Protocol):
    def parse(self, path: str, data: bytes) -> SourceFile:
        """Parse source bytes at a snapshot-relative path."""
        ...
