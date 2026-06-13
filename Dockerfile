# Multi-stage build: compile in a full toolchain image, ship a tiny runtime.
FROM rust:1.83-slim AS builder

WORKDIR /build

# Cache dependencies separately from source for faster rebuilds.
COPY Cargo.toml Cargo.lock ./
COPY crates/core/Cargo.toml crates/core/
COPY crates/cli/Cargo.toml crates/cli/
RUN mkdir -p crates/core/src crates/cli/src \
    && echo "fn main() {}" > crates/cli/src/main.rs \
    && echo "" > crates/core/src/lib.rs \
    && cargo build --release 2>/dev/null || true

# Build the real sources.
COPY . .
RUN touch crates/core/src/lib.rs crates/cli/src/main.rs \
    && cargo build --release --bin metabeam

# Minimal runtime image.
FROM debian:bookworm-slim
LABEL org.opencontainers.image.source="https://github.com/rgcsekaraa/metabeam"
LABEL org.opencontainers.image.description="Metadata extraction for any file type"
LABEL org.opencontainers.image.licenses="MIT OR Apache-2.0"

COPY --from=builder /build/target/release/metabeam /usr/local/bin/metabeam

# Run as a non-root user.
RUN useradd --create-home --uid 10001 metabeam
USER metabeam

ENTRYPOINT ["metabeam"]
CMD ["--help"]
