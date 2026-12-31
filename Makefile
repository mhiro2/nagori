.DEFAULT_GOAL := help

.PHONY: help
help: ## Show available make targets.
	@awk 'BEGIN { FS = ":.*##" } \
		/^## .* ##$$/ { \
			title = $$0; \
			gsub(/^## /, "", title); \
			gsub(/ ##$$/, "", title); \
			printf "\n\033[1m%s\033[0m\n", title; \
			next; \
		} \
		/^[a-zA-Z0-9][a-zA-Z0-9_-]+:.*##/ { \
			desc = $$2; \
			gsub(/^[ \t]+/, "", desc); \
			printf "  \033[36m%-24s\033[0m %s\n", $$1, desc; \
		}' $(MAKEFILE_LIST)

## Setup ##

.PHONY: setup-tools
setup-tools: ## Install dev tooling.
	cargo install cargo-llvm-cov cargo-deny cargo-nextest --locked

## Format ##

.PHONY: fmt
fmt: rust-fmt desktop-fmt ## Format all code (Rust + frontend).

.PHONY: fmt-check
fmt-check: rust-fmt-check desktop-fmt-check ## Check formatting without modifying files.

.PHONY: rust-fmt
rust-fmt: ## Format Rust code.
	cargo fmt --all

.PHONY: rust-fmt-check
rust-fmt-check: ## Check Rust formatting.
	cargo fmt --all -- --check

.PHONY: desktop-fmt
desktop-fmt: ## Format frontend code (oxfmt).
	pnpm fmt

.PHONY: desktop-fmt-check
desktop-fmt-check: ## Check frontend formatting.
	pnpm fmt:check

## Lint ##

.PHONY: lint
lint: rust-lint desktop-lint ## Lint all code (clippy + oxlint).

.PHONY: rust-lint
rust-lint: ## Run clippy across the workspace with warnings escalated to errors.
	cargo clippy --workspace --all-targets -- -D warnings

# Cross-target checks below catch platform-cfg breakage early without
# needing the full mingw / glibc toolchain. We scope them to the
# nagori-platform-{windows,linux} crates because nagori-cli pulls in C
# deps (cc-rs) that require x86_64-w64-mingw32-gcc on macOS hosts.
# Run `rustup target add x86_64-pc-windows-gnu x86_64-unknown-linux-gnu`
# once before invoking these.

.PHONY: rust-check-windows
rust-check-windows: ## cargo check nagori-platform-windows for x86_64-pc-windows-gnu.
	cargo check -p nagori-platform-windows --target x86_64-pc-windows-gnu --all-targets

.PHONY: rust-check-linux
rust-check-linux: ## cargo check nagori-platform-linux for x86_64-unknown-linux-gnu.
	cargo check -p nagori-platform-linux --target x86_64-unknown-linux-gnu --all-targets

.PHONY: rust-check-targets
rust-check-targets: rust-check-windows rust-check-linux ## Cross-check Windows + Linux platform crates from this host.

.PHONY: rust-lint-windows
rust-lint-windows: ## Run clippy on nagori-platform-windows for the Windows target.
	cargo clippy -p nagori-platform-windows --target x86_64-pc-windows-gnu --all-targets -- -D warnings

.PHONY: rust-lint-linux
rust-lint-linux: ## Run clippy on nagori-platform-linux for the Linux target.
	cargo clippy -p nagori-platform-linux --target x86_64-unknown-linux-gnu --all-targets -- -D warnings

.PHONY: rust-lint-targets
rust-lint-targets: rust-lint-windows rust-lint-linux ## Lint Windows + Linux platform crates from this host.

.PHONY: desktop-lint
desktop-lint: ## Lint frontend (oxlint).
	pnpm lint

.PHONY: desktop-typecheck
desktop-typecheck: ## Type-check frontend (tsc + svelte-check).
	pnpm typecheck
	pnpm check

## Test ##

.PHONY: test
test: rust-test desktop-test ## Run Rust + frontend tests.

.PHONY: rust-test
rust-test: ## Run workspace Rust tests (nextest; excludes doctests).
	cargo nextest run --workspace

.PHONY: rust-test-doc
rust-test-doc: ## Run workspace doctests (nextest does not run these).
	cargo test --workspace --doc

.PHONY: rust-test-coverage
rust-test-coverage: ## Run workspace Rust tests with coverage and write lcov.info.
	cargo llvm-cov nextest --workspace --lcov --output-path lcov.info

.PHONY: desktop-test
desktop-test: ## Run frontend tests (vitest).
	pnpm test

.PHONY: desktop-test-coverage
desktop-test-coverage: ## Run frontend tests with coverage and write apps/desktop/coverage/lcov.info.
	pnpm --filter @nagori/desktop run test:coverage

## Bench ##

.PHONY: bench
bench: ## Run the search-latency harness (representative subset: every dataset @10k + text @100k).
	NAGORI_BENCH_SIZES=10000,100000 cargo bench -p nagori-storage --bench storage_search

.PHONY: bench-full
bench-full: ## Run the full search-latency matrix (every dataset at every size; heavy 100k populate).
	NAGORI_BENCH_FULL=1 NAGORI_BENCH_SIZES=10000,100000 cargo bench -p nagori-storage --bench storage_search

.PHONY: bench-palette
bench-palette: ## Time the palette's rendering in WKWebView against a synthetic history (macOS).
	scripts/bench-palette.sh

## Build & Run ##

.PHONY: icons
icons: ## Render the bundled icons from assets/brand (macOS).
	node scripts/build-icons.mjs

.PHONY: build
build: rust-build desktop-build ## Build Rust crates and the desktop app together.

.PHONY: rust-build
rust-build: ## Build the workspace in debug mode.
	cargo build --workspace

.PHONY: desktop-build
desktop-build: ## Bundle-build the desktop app (Tauri) with the bundled nagori CLI.
	pnpm --filter @nagori/desktop exec tauri build --config src-tauri/tauri.bundle.conf.json

.PHONY: run
run: ## Run the nagori daemon in the foreground.
	cargo run --bin nagori -- daemon run

.PHONY: dev-desktop
dev-desktop: ## Run the desktop app with hot reload (tauri dev).
	pnpm --filter @nagori/desktop exec tauri dev

.PHONY: clean
clean: ## Remove build artifacts.
	cargo clean
	rm -rf apps/desktop/dist

## Audit ##

.PHONY: deny-check
deny-check: ## Run cargo-deny across advisories, bans, licenses, and sources.
	cargo deny check all
