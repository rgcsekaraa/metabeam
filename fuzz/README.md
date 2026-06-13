# Fuzzing metabeam

This directory holds the [`cargo-fuzz`](https://github.com/rust-fuzz/cargo-fuzz)
target for the parse pipeline. It feeds arbitrary bytes through the default
registry and checks the core invariant: no input may cause a panic, an abort,
or a hang.

## Requirements

cargo-fuzz needs a nightly toolchain (it relies on libFuzzer and sanitizer
support):

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
```

## Running

```sh
cargo +nightly fuzz run parse
```

Let it run as long as you like. To reproduce a crash from a saved artifact:

```sh
cargo +nightly fuzz run parse fuzz/artifacts/parse/crash-<hash>
```

## Relationship to the test suite

The `random_inputs_never_panic` test in `crates/core/tests/integration.rs`
runs a smaller randomized sweep on stable Rust as part of `cargo test`, so the
same invariant is guarded on every push even without nightly. The fuzz target
here explores far more of the input space and is the right tool before a
release or after touching any byte-parsing code.

Every panic these tools have found was a missing bounds check in an extractor;
the fix is always checked indexing (`data.get(..)`) or saturating arithmetic on
offsets.
