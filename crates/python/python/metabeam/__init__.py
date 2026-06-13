"""Metadata extraction for any file type."""

from ._metabeam import __version__, parse, parse_bytes

__all__ = ["parse", "parse_bytes", "__version__"]
