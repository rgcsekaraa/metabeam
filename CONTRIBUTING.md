# Contributing to metabeam

Thanks for your interest in improving metabeam. This guide explains how the
project is laid out, how to make a change, and how to add support for a new
file format (the most common contribution).

## Quick start

```sh
git clone https://github.com/rgcsekaraa/metabeam
cd metabeam
make check        # format check, lint, and tests: the same gates CI enforces
make run FILE=path/to/some/file
```

You need a Rust toolchain (1.75 or newer). Everything else is handled by
`cargo`. If you prefer containers, `make dev` drops you into a shell with the
full toolchain.

## Repository layout

```
metabeam/
  crates/
    core/        The library: value model, extractor trait, and all extractors
      src/
        value.rs        The dynamic Value type and Namespace
        extractor.rs    The Extractor trait and the Registry
        extractors/     One module per format
      tests/            Integration tests over the public API
    cli/         The command-line front end
  docs/          Design notes and the architecture overview
  Makefile       Developer task runner (run `make help`)
  Dockerfile     Minimal runtime image
```

## Development workflow

1. Create a branch for your change.
2. Make your edits.
3. Run `make check`. This must pass before you open a pull request.
4. Add or update tests that cover your change.
5. Open a pull request describing what changed and why.

The CI pipeline runs `make check` plus `make ascii-check` on Linux, macOS, and
Windows. A pull request that is green locally will almost always be green in CI.

## Coding standards

- **Formatting and lints are not optional.** `cargo fmt` and a clippy run with
  `-D warnings` both gate every pull request.
- **ASCII only in source.** No smart quotes, em dashes, or other non-ASCII
  punctuation in code or docs. `make ascii-check` enforces this.
- **Comments explain why, not what.** Assume the reader can read Rust. A good
  comment gives the reason for a non-obvious choice or cites a spec; it does not
  narrate the code line by line.
- **Never panic on untrusted input.** Extractors parse arbitrary bytes. Use
  checked indexing (`data.get(..)`), checked arithmetic on offsets, and bounded
  loops. A malformed file must produce an error or partial result, never a crash.
- **Errors are isolated.** Returning an `ExtractError` records a diagnostic for
  your extractor and never stops the others from running.

## Adding support for a new format

Adding a format means writing one self-contained module and registering it.
You never modify existing extractors. Here is the complete process.

### 1. Write the extractor module

Create `crates/core/src/extractors/myformat.rs`:

```rust
//! One-line summary of the format and what this extractor reads.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::Namespace;

pub struct MyFormatExtractor;

impl Extractor for MyFormatExtractor {
    fn name(&self) -> &'static str {
        "myformat"
    }

    fn supports(&self, probe: &Probe) -> bool {
        // Identify by magic bytes, never by extension.
        probe.head.starts_with(b"MAGIC")
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;
        if data.len() < 8 {
            return Err(ExtractError::malformed("myformat", "header too short"));
        }

        let mut ns = Namespace::new("myformat");
        ns.set("width", u16::from_le_bytes([data[4], data[5]]) as u64);
        // ... read whatever the format exposes ...
        Ok(ns)
    }
}
```

Key rules for the body:

- Use `data.get(range)` or explicit length checks before every index.
- When advancing an offset in a loop, use `checked_add` and break on overflow
  or non-progress, so a hostile length field cannot cause an infinite loop.
- Emit whatever you find. There is no fixed schema; just `ns.set(key, value)`.

### 2. Register it

In `crates/core/src/extractors/mod.rs`, add:

```rust
pub mod myformat;
```

In `crates/core/src/extractor.rs`, inside `Registry::with_defaults`, add:

```rust
r.register(Box::new(crate::extractors::myformat::MyFormatExtractor));
```

### 3. Test it

Every extractor has unit tests at the bottom of its module. A shared test
helper (`crate::extractor::testutil`) removes the boilerplate of building a
`Probe` and running an extractor over bytes:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractor::testutil::{run, supports};
    use crate::value::Value;

    #[test]
    fn supports_its_magic() {
        assert!(supports(&MyFormatExtractor, b"MAGIC...."));
        assert!(!supports(&MyFormatExtractor, b"other"));
    }

    #[test]
    fn reads_dimensions() {
        let data = /* construct a minimal valid header */;
        let ns = run(&MyFormatExtractor, &data).unwrap();
        assert_eq!(ns.fields["width"], Value::UInt(640));
    }

    #[test]
    fn truncated_input_does_not_panic() {
        let _ = run(&MyFormatExtractor, b"MAGIC"); // must return, not panic
    }
}
```

Cover at least these cases: the `supports` gate (accepts its magic, rejects
others), a happy-path decode with assertions on the fields, and a truncated or
malformed input that must not panic. Use known-answer values where you can
(a documented test vector, an analytically derived number) rather than values
copied from your own output, so the test confirms correctness rather than just
pinning current behavior.

Also add a truncated-header case to the `truncated_garbage_never_panics` test
in `crates/core/tests/integration.rs`. That test, plus the randomized
`random_inputs_never_panic` test and the fuzz target, are the safety net that
proves the parser cannot crash on hostile input.

### 4. Run the gates

```sh
make check
```

That is the whole process. A new format is one new file plus two one-line
registrations, and it cannot break any existing extractor.

## Testing

The Rust suite runs with `make test` (or `cargo test --all`). The bindings have
their own suites: `make python-test` runs the pytest suite in
`crates/python/tests`, and `make node-test` runs the `node:test` suite in
`crates/node`. `make test-all` runs all three. CI runs every suite on each push.

## Reporting bugs

Open an issue with the file type, what you expected, and what happened. If you
can attach a small sample file that reproduces the problem, that is ideal. For
a crash, include the panic message and the output of `metabeam --version`.

## License

By contributing you agree that your contributions are licensed under the same
terms as the project: MIT OR Apache-2.0.
