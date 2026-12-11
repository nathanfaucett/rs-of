set shell := ["bash", "-cu"]

# Default task when invoking `just` with no arguments.
default: help

help:
    @printf "Available recipes:\n"
    @printf "  build          Build all workspace crates\n"
    @printf "  build-release  Build all workspace crates in release mode\n"
    @printf "  check          Check all workspace crates\n"
    @printf "  test           Run workspace tests\n"
    @printf "  clippy         Run clippy for all targets and workspace crates\n"
    @printf "  clippy-fix     Run clippy with --fix for all targets and workspace crates\n"
    @printf "  crap           Run CRAP\n"
    @printf "  crap-summary   Run CRAP and get a summary\n"
    @printf "  fmt            Format all workspace crates\n"
    @printf "  fmt-check      Check formatting for all workspace crates\n"
    @printf "  clean          Remove build artifacts\n"
    @printf "  doc            Build workspace documentation\n"

    @printf "  sdk-build      Build TypeScript SDK packages\n"
    @printf "  build-wasm     Build all WASM crates for wasm32-unknown-unknown\n"
    @printf "  test-wasm      Run browser tests for WASM crates\n"
    @printf "  npm-lint       Lint npm workspace with biome\n"
    @printf "  idp [CONFIG]   Run the IdP server via portless (cargo run)\n"
    @printf "  management [CONFIG] Run the Management server via portless (cargo run)\n"
    @printf "  device [CONFIG] Run the Device server via portless (cargo run)\n"
    @printf "  storage [CONFIG] Run the Storage server via portless (cargo run)\n"
    @printf "  unified        Run Node setup via Portless (cargo run)\n"
    @printf "  unified-seeded  Run the explicit seeded fixture via Portless\n"
    @printf "  openapi-export Export OpenAPI spec\n"
    @printf "  openapi-generate Generate TypeScript clients\n"

build:
    cargo build --workspace

build-release:
    cargo build --workspace --release

check:
    cargo check --workspace

sdk-build:
    pnpm sdk:build

# Workspace defaults plus the feature sets used by real build targets:
# db facade backends, device/idp persistence, local keyring, and WS sync.
test: sdk-build
    CARGO_INCREMENTAL=0 RUST_MIN_STACK=67108864 cargo test --workspace --all-targets
    CARGO_INCREMENTAL=0 RUST_MIN_STACK=67108864 cargo test -p of-db --features native,remote,server
    CARGO_INCREMENTAL=0 RUST_MIN_STACK=67108864 cargo test -p device-service --features ofdb
    CARGO_INCREMENTAL=0 RUST_MIN_STACK=67108864 cargo test -p idp-service --features ofdb,local-private-keys
    CARGO_INCREMENTAL=0 RUST_MIN_STACK=67108864 cargo test -p storage-server --features sync

clippy:
    cargo clippy --workspace --all-targets -- -D warnings

clippy-fix:
    cargo clippy --workspace --all-targets --fix --allow-dirty --broken-code -- -D warnings

crap *args: sdk-build
    RUST_MIN_STACK=67108864 cargo llvm-cov --workspace --lcov --output-path /tmp/lcov.info && cargo crap --workspace --lcov /tmp/lcov.info  {{ args }}

crap-summary:
    just crap --summary

cov: sdk-build
    RUST_MIN_STACK=67108864 cargo llvm-cov --workspace --open

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

clean:
    cargo clean

doc:
    cargo doc --workspace --no-deps


# TypeScript/WASM
npm-install:
    pnpm install --frozen-lockfile

build-wasm:
    pnpm --filter @ofsdk/sql run build:wasm
    pnpm --filter @ofsdk/kv run build:wasm
    pnpm --filter @ofsdk/file-system run build:wasm
    pnpm --filter @ofsdk/net run build:wasm

test-wasm:
    wasm-pack test --headless --chrome packages/sql/pkg packages/kv/pkg packages/net/pkg packages/file-system/pkg
    wasm-pack test --headless --chrome db/wasm

npm-lint:
    pnpm lint

idp config="config/idp/config.yaml" *args:
    npx portless run --name idp cargo run -p idp-server --features cli --bin idp-server -- --config "{{ config }}" {{ args }}

management config="config/management/config.yaml" *args:
    npx portless run --name management cargo run -p management-server --features cli --bin management-server -- --config "{{ config }}" {{ args }}

device config="config/device/config.yaml" *args:
    npx portless run --name device cargo run -p device-server --features cli --bin device-server -- --config "{{ config }}" {{ args }}

storage config="config/storage/config.yaml" *args:
    npx portless run --name storage cargo run -p storage-server --features cli --bin storage-server -- --config "{{ config }}" {{ args }}

unified *args:
    pnpm exec portless run --name unified cargo run --locked -p unified-server -- setup {{ args }}

unified-seeded *args:
    pnpm exec portless run --name unified cargo run --locked -p unified-server --features test-fixtures -- seeded {{ args }}

openapi-export:
    pnpm openapi:export

openapi-generate:
    pnpm openapi
