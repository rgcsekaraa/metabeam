# Publishing metabeam

metabeam ships three artifacts from one codebase:

- a Rust CLI and library crate, published to **crates.io**
- a Python package, published to **PyPI** (`pip install metabeam`)
- a Node package, published to **npm** (`npm install metabeam`)

The Python and Node packages contain a **compiled native extension**, so unlike
a pure-Python or pure-JS package, a release is not a single upload. Each must be
built once per target platform (Linux, macOS, Windows; x64 and arm64) and all of
those binaries are published together so users on any OS can install. The
practical way to do this is in CI; doing it by hand only produces a build for the
machine you are on.

## One-time setup

1. Repository URLs already point at `github.com/rgcsekaraa/metabeam` across
   `Cargo.toml`, `crates/node/Cargo.toml`, `crates/python/Cargo.toml`,
   `crates/python/pyproject.toml`, and `crates/node/package.json`. Update them
   if you fork the project under a different owner.
2. Reserve the names while they are free (names are first-come, first-served and
   cannot be reserved any other way):
   - crates.io: `cargo publish` a `0.0.1` placeholder of `metabeam-core` and `metabeam`.
   - PyPI: register an account, then the first `twine upload` claims the name.
   - npm: the first `npm publish` claims the name.
3. Create API tokens and store them as repository secrets for CI:
   - `CARGO_REGISTRY_TOKEN` (from crates.io account settings)
   - `PYPI_API_TOKEN` (from PyPI account settings; or use Trusted Publishing)
   - `NPM_TOKEN` (from npmjs.com account settings)

## crates.io (Rust)

The core library must be published before anything that depends on it.

```sh
# from the repo root
cargo publish -p metabeam-core      # the library
cargo publish -p metabeam           # the CLI (depends on metabeam-core)
```

If the CLI fails because crates.io has not yet indexed the freshly published
core, wait a minute and retry.

## PyPI (Python)

`maturin` builds the wheels. A wheel is platform-specific, so a real release
builds many wheels plus one source distribution (sdist).

### Manual single-platform test (only installs on a matching machine)

```sh
cd crates/python
pip install maturin twine
maturin build --release            # writes a wheel under target/wheels/
twine upload target/wheels/*        # needs PyPI credentials
```

### Real multi-platform release (recommended)

Use maturin's GitHub Action, which builds wheels for Linux (x86_64, aarch64,
musl), macOS (x86_64, arm64), and Windows, then uploads them all. A minimal
workflow:

```yaml
# .github/workflows/release-python.yml
name: release-python
on:
  push:
    tags: ["v*"]
jobs:
  wheels:
    strategy:
      matrix:
        os: [ubuntu-latest, macos-latest, windows-latest]
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-python@v5
        with: { python-version: "3.12" }
      - name: Build wheels
        uses: PyO3/maturin-action@v1
        with:
          command: build
          args: --release --manifest-path crates/python/Cargo.toml
          sccache: "true"
      - uses: actions/upload-artifact@v4
        with: { name: wheels-${{ matrix.os }}, path: target/wheels/*.whl }
  publish:
    needs: wheels
    runs-on: ubuntu-latest
    steps:
      - uses: actions/download-artifact@v4
        with: { path: dist, merge-multiple: true }
      - uses: pypa/gh-action-pypi-publish@release/v1
        with:
          packages-dir: dist
          # configure Trusted Publishing on PyPI, or pass password: ${{ secrets.PYPI_API_TOKEN }}
```

Tagging a commit `vX.Y.Z` then builds and publishes the wheels.

## npm (Node)

metabeam ships as a single npm package (`metabeam`) that bundles the native
addon for every platform. The package's generated `index.js` loads the matching
`metabeam.<platform>.node` file at runtime. This keeps the install name a plain
`npm install metabeam` and avoids per-platform sub-packages (napi-rs's default
split layout creates names like `metabeam-win32-x64-msvc`, which npm's spam
filter can reject for a new account).

The tradeoff is download size: the package contains all platforms' binaries
(about 2 MB packed), so every user gets all of them. For a small library this
is fine; revisit it only if size becomes a concern.

### Manual single-platform test (only loads on a matching machine)

```sh
cd crates/node
npm install
npx napi build --platform --release    # writes the .node addon + index.js/.d.ts
npm publish                            # needs npm credentials
```

### Real multi-platform release (recommended)

This is what `.github/workflows/release-node.yml` automates on a version tag:

1. A build matrix runs `napi build --platform --release --target <triple>` on a
   native runner per platform (including `ubuntu-24.04-arm` for aarch64 Linux,
   to avoid cross-linking), uploading each `metabeam.<platform>.node`.
2. The publish job regenerates `index.js`/`index.d.ts` with `napi build`, copies
   every uploaded `.node` into `crates/node`, and runs a single
   `npm publish --access public`.

The `files` field in `package.json` includes `*.node`, so all binaries are
packed into the one published tarball.

## Version bumping

Keep the three versions in lockstep so a given metabeam version means the same
thing everywhere:

- Rust: `version` in `Cargo.toml` (workspace) and the binding crates' `Cargo.toml`.
- Python: derived automatically from the crate version (`dynamic = ["version"]`).
- Node: `version` in `crates/node/package.json`.

Tag the release `vX.Y.Z` to trigger the CI workflows above.
