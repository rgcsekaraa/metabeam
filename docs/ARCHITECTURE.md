# Architecture

metabeam is a small core library with a thin CLI on top. The design has three
pieces: a dynamic value model, an extractor trait, and a registry that runs
every matching extractor over the input.

## The value model

Metadata across file formats does not fit one fixed schema, so extractors emit
a `Value`: a recursive enum covering nulls, booleans, integers, floats,
rationals (common in EXIF), text, raw bytes, lists, and maps. Each extractor
writes into a `Namespace`, which is a named map of values. The final report is
a map from namespace name to its fields, serialized to JSON.

This is the same approach mature tools like ExifTool take: rather than forcing
every format into shared fields, expose what each format actually contains and
let the caller pick out what they need.

## The extractor trait

An `Extractor` has three methods: `name` (its namespace), `supports` (a cheap
check against the probe), and `extract` (the real work). The probe carries the
detected MIME type, the canonical extension, the first few kilobytes for
sniffing, and the total length.

Extractors read from a `Source`, which is any `Read + Seek`. This is what lets
the same code run over a file path, an in-memory buffer, or a stream, and it is
what future language bindings will pass bytes through.

## The registry

`Registry::with_defaults` holds every built-in extractor. For a given input it
detects the type from magic bytes, builds the probe, then runs every extractor
whose `supports` returns true. Several extractors can match one file: a JPEG
produces a `file` namespace (hashes, entropy, MIME), a `jpeg` namespace
(segment structure), and an `exif` namespace (camera tags and GPS).

Each extractor runs independently. If one returns an error, that error is
recorded against its name and the others still run. This keeps a single broken
or malformed section from losing all the metadata in a file.

## Safety

Every extractor parses untrusted bytes, so the core rule is that no input can
cause a panic, an infinite loop, or unbounded memory use. In practice that
means checked indexing, checked arithmetic on offsets, and bounded loops. The
`truncated_garbage_never_panics` integration test feeds malformed headers for
every supported format as a regression guard.

## Adding a format

See CONTRIBUTING.md. The short version: one new module implementing
`Extractor`, plus two one-line registrations. Existing extractors are never
touched, so the blast radius of a new format is exactly the new file.
