"""Metadata extraction for any file type."""

from typing import Any

__version__: str

def parse(path: str) -> dict[str, Any]:
    """Parse a file by path and return its metadata as a dict.

    Args:
        path: Filesystem path to the file to inspect.

    Returns:
        A dict mapping each namespace ("file", "jpeg", "exif", ...) to its
        extracted fields.

    Raises:
        OSError: If the file cannot be read.
    """
    ...

def parse_bytes(data: bytes) -> dict[str, Any]:
    """Parse an in-memory buffer and return its metadata as a dict.

    Args:
        data: The raw bytes of the file to inspect.

    Returns:
        A dict mapping each namespace to its extracted fields.
    """
    ...
