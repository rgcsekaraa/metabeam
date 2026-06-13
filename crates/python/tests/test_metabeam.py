"""Tests for the metabeam Python bindings.

These exercise the public API surface (parse, parse_bytes) and its error
behavior. They construct small valid files in memory so the suite has no
external fixtures and runs anywhere.
"""

import struct
import zlib

import pytest

import metabeam


def _png_chunk(ctype: bytes, body: bytes) -> bytes:
    crc = zlib.crc32(ctype + body) & 0xFFFFFFFF
    return struct.pack(">I", len(body)) + ctype + body + struct.pack(">I", crc)


def tiny_png() -> bytes:
    """A minimal valid 2x3 RGBA PNG with a text chunk."""
    sig = bytes([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
    ihdr = struct.pack(">IIBBBBB", 2, 3, 8, 6, 0, 0, 0)
    return (
        sig
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"tEXt", b"Author\x00tester")
        + _png_chunk(b"IEND", b"")
    )


def test_module_has_version():
    assert isinstance(metabeam.__version__, str)
    assert metabeam.__version__


def test_public_api_is_exported():
    assert hasattr(metabeam, "parse")
    assert hasattr(metabeam, "parse_bytes")


def test_parse_bytes_returns_dict():
    report = metabeam.parse_bytes(tiny_png())
    assert isinstance(report, dict)
    assert "file" in report
    assert "png" in report


def test_parse_bytes_reads_png_geometry():
    report = metabeam.parse_bytes(tiny_png())
    assert report["png"]["width"] == 2
    assert report["png"]["height"] == 3
    assert report["png"]["color_type"] == "RGBA"


def test_parse_bytes_reads_text_chunk():
    report = metabeam.parse_bytes(tiny_png())
    assert report["png"]["text"]["Author"] == "tester"


def test_file_namespace_has_hash_and_mime():
    report = metabeam.parse_bytes(tiny_png())
    file_ns = report["file"]
    assert file_ns["mime_detected"] == "image/png"
    assert len(file_ns["sha256"]) == 64


def test_parse_reads_from_path(tmp_path):
    path = tmp_path / "sample.png"
    path.write_bytes(tiny_png())
    report = metabeam.parse(str(path))
    assert report["png"]["width"] == 2
    assert report["file"]["name"] == "sample.png"


def test_parse_missing_file_raises_oserror():
    with pytest.raises(OSError):
        metabeam.parse("/this/path/does/not/exist")


def test_parse_bytes_on_empty_input_does_not_raise():
    report = metabeam.parse_bytes(b"")
    # Only the universal file namespace applies to unrecognized empty input.
    assert "file" in report
    assert report["file"]["size_bytes"] == 0


def test_parse_bytes_on_garbage_does_not_raise():
    report = metabeam.parse_bytes(b"\x00\x01\x02not a real file\xff")
    assert isinstance(report, dict)
    assert "file" in report


def test_extension_mismatch_is_visible(tmp_path):
    # PNG bytes saved under a .txt name.
    path = tmp_path / "spoofed.txt"
    path.write_bytes(tiny_png())
    report = metabeam.parse(str(path))
    assert report["file"]["extension_claimed"] == "txt"
    assert report["file"]["mime_detected"] == "image/png"


def test_functions_have_docstrings():
    assert metabeam.parse.__doc__
    assert metabeam.parse_bytes.__doc__
