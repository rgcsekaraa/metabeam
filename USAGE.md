# Using metabeam

metabeam reads a file and returns everything it can identify about it. Detection
is by content (magic bytes), never by file extension, so a PNG renamed to
`.txt` is still recognized as a PNG, and the mismatch is reported.

Every result is a set of **namespaces**. The `file` namespace is always present
(size, SHA-256, CRC-32, entropy, detected MIME). Format-specific namespaces are
added when they apply: `png`, `jpeg`, `gif`, `id3`, `mp4`, `elf`, `zip`, and so
on. A single file can produce several at once.

## Command line

```sh
metabeam path/to/file.png
```

Output is JSON, suitable for piping into `jq`:

```sh
metabeam photo.jpg | jq '.file.sha256'
metabeam photo.jpg | jq '.jpeg.quality_estimate'

# Detect a spoofed extension: compare claimed vs detected
metabeam document.txt | jq '{claimed: .file.extension_claimed, real: .file.mime_detected}'
```

Use `--compact` for single-line JSON, and the exit code is non-zero if the file
cannot be read, so it composes in scripts.

## Python

Install:

```sh
pip install metabeam
```

```python
import metabeam

# Parse a file from disk. Raises OSError if it cannot be read.
report = metabeam.parse("sample.png")

print(report["file"]["mime_detected"])   # "image/png"
print(report["file"]["sha256"])          # full hex digest
print(report["png"]["width"], report["png"]["height"])  # 800 600
print(report["png"]["color_type"])       # "RGBA"
print(report["png"]["text"])             # {"Author": "Ada Lovelace"}

# Parse bytes that never touch disk (an upload, a download, a DB blob).
with open("sample.png", "rb") as f:
    report = metabeam.parse_bytes(f.read())

# The result is a plain dict, so it serializes directly.
import json
print(json.dumps(report, indent=2))
```

A practical pattern: validate that an upload is really the type it claims.

```python
import metabeam

def is_real_png(data: bytes) -> bool:
    report = metabeam.parse_bytes(data)
    return report["file"]["mime_detected"] == "image/png"
```

## Node

Install:

```sh
npm install metabeam
```

```js
const metabeam = require("metabeam");
const fs = require("fs");

// Parse a file from disk. Throws if it cannot be read.
const report = metabeam.parse("sample.png");

console.log(report.file.mime_detected);  // "image/png"
console.log(report.file.sha256);         // full hex digest
console.log(report.png.width, report.png.height);  // 800 600
console.log(report.png.color_type);      // "RGBA"
console.log(report.png.text);            // { Author: "Ada Lovelace" }

// Parse a Buffer directly (e.g. an HTTP upload body).
const buf = fs.readFileSync("sample.png");
const fromBytes = metabeam.parseBytes(buf);
console.log(Object.keys(fromBytes));     // [ "file", "png" ]
```

ESM / TypeScript import:

```ts
import { parse, parseBytes } from "metabeam";

const report = parse("sample.png");
```

A practical pattern: reject mismatched uploads in an Express handler.

```js
const metabeam = require("metabeam");

app.post("/upload", (req, res) => {
  const report = metabeam.parseBytes(req.body);          // req.body is a Buffer
  if (report.file.mime_detected !== "image/png") {
    return res.status(400).send("expected a PNG");
  }
  // ... store it ...
});
```

## What you get back

The shape is the same across all three languages (JSON object / dict / object):

```json
{
  "file": {
    "name": "sample.png",
    "size_bytes": 76,
    "mime_detected": "image/png",
    "extension_claimed": "png",
    "sha256": "2d76b48c...",
    "crc32": "9033d65b",
    "entropy_bits_per_byte": 4.803
  },
  "png": {
    "width": 800,
    "height": 600,
    "bit_depth": 8,
    "color_type": "RGBA",
    "interlaced": false,
    "text": { "Author": "Ada Lovelace" }
  }
}
```

The exact fields depend on the file. A FLAC, an ELF binary, and a docx each fill
in their own namespace with the fields that make sense for that format.
