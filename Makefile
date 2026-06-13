# metabeam developer tasks.
# Run `make help` to see everything available.

CARGO ?= cargo
BIN    := target/release/metabeam

.DEFAULT_GOAL := help

##@ General

.PHONY: help
help: ## Show this help.
	@awk 'BEGIN {FS = ":.*##"; printf "\nUsage: make \033[36m<target>\033[0m\n"} \
	/^[a-zA-Z_0-9-]+:.*?##/ { printf "  \033[36m%-18s\033[0m %s\n", $$1, $$2 } \
	/^##@/ { printf "\n\033[1m%s\033[0m\n", substr($$0, 5) }' $(MAKEFILE_LIST)

##@ Build

.PHONY: build
build: ## Build all crates in release mode.
	$(CARGO) build --release

.PHONY: debug
debug: ## Build all crates in debug mode.
	$(CARGO) build

.PHONY: install
install: ## Install the metabeam CLI to ~/.cargo/bin.
	$(CARGO) install --path crates/cli

##@ Quality

.PHONY: check
check: fmt-check lint test ## Run every check the CI runs (format, lint, test).

.PHONY: test
test: ## Run the Rust test suite.
	$(CARGO) test --all

.PHONY: test-all
test-all: test python-test node-test ## Run Rust, Python, and Node test suites.

.PHONY: lint
lint: ## Run clippy with warnings denied.
	$(CARGO) clippy --all-targets --all-features -- -D warnings

.PHONY: fmt
fmt: ## Format the code.
	$(CARGO) fmt --all

.PHONY: fmt-check
fmt-check: ## Verify formatting without changing files.
	$(CARGO) fmt --all --check

.PHONY: audit
audit: ## Check dependencies for known vulnerabilities (needs cargo-audit).
	$(CARGO) audit

.PHONY: ascii-check
ascii-check: ## Fail if any source file contains non-ASCII characters.
	@! grep -rnP '[^\x00-\x7F]' --include='*.rs' --include='*.md' --include='*.toml' crates README.md \
		|| (echo "non-ASCII characters found above" && exit 1)
	@echo "ASCII check passed"

##@ Run

.PHONY: run
run: build ## Run against a file: make run FILE=path/to/file.
	@test -n "$(FILE)" || (echo "usage: make run FILE=path/to/file" && exit 1)
	$(BIN) $(FILE)

##@ Bindings

.PHONY: python
python: ## Build the Python wheel (needs maturin).
	cd crates/python && maturin build --release

.PHONY: python-dev
python-dev: ## Build and install the Python module into the active venv.
	cd crates/python && maturin develop

.PHONY: node
node: ## Build the Node native addon (needs the napi CLI).
	cd crates/node && npm install && npx napi build --platform --release

.PHONY: python-test
python-test: ## Build and test the Python bindings (needs maturin + pytest).
	cd crates/python && maturin develop && python -m pytest tests/ -v

.PHONY: node-test
node-test: node ## Build and test the Node bindings.
	cd crates/node && node --test

##@ Docker

.PHONY: docker-build
docker-build: ## Build the runtime Docker image.
	docker build -t metabeam:latest .

.PHONY: docker-run
docker-run: ## Run metabeam in Docker against a file: make docker-run FILE=path.
	@test -n "$(FILE)" || (echo "usage: make docker-run FILE=path" && exit 1)
	docker run --rm -v "$(CURDIR):/data:ro" metabeam:latest /data/$(FILE)

.PHONY: dev
dev: ## Open a shell in the development container.
	docker build -f Dockerfile.dev -t metabeam-dev . && \
	docker run --rm -it -v "$(CURDIR):/work" metabeam-dev

##@ Fuzzing

.PHONY: fuzz
fuzz: ## Run the fuzz target (needs nightly + cargo-fuzz).
	cargo +nightly fuzz run parse

##@ Maintenance

.PHONY: clean
clean: ## Remove build artifacts.
	$(CARGO) clean

.PHONY: doc
doc: ## Build and open the API documentation.
	$(CARGO) doc --no-deps --open
