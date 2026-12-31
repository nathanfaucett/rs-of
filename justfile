set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes
default:
    @just --list --unsorted

# Report missing tools and libraries
[group('setup')]
doctor:
    @scripts/doctor.sh

# Install dependencies and build the frontend packages
[group('setup')]
setup:
    pnpm install --frozen-lockfile --ignore-scripts
    # Install the shared binary before parallel package builds invoke its wrapper.
    pnpm rebuild wasm-pack
    pnpm exec playwright install chromium
    pnpm frontend:prepare

# Check formatting, lint, and types; pass a crate or @ofsdk package to focus
[group('verify')]
check target="":
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ target }}" in
      "") just fmt-check check-web clippy ;;
      @*)
        pnpm --filter "{{ target }}" run lint
        pnpm exec turbo run check --filter="{{ target }}"
        ;;
      *)
        cargo fmt -p "{{ target }}" -- --check
        cargo clippy -p "{{ target }}" --all-targets -- -D warnings
        ;;
    esac

# Run tests; pass a crate or @ofsdk package to focus, then extra cargo arguments
[group('verify')]
test target="" *args:
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ target }}" in
      "") just test-web test-rust test-browser ;;
      @*) pnpm exec turbo run test --filter="{{ target }}" ;;
      *) cargo test -p "{{ target }}" {{ args }} ;;
    esac

# Run every check CI requires, except the image, desktop, and mobile builds
[group('verify')]
ci: check test build-apps openapi-check test-extension test-sync

# Format Rust and web sources
[group('verify')]
fmt:
    cargo fmt --all
    pnpm format:fix

# Check Rust formatting
[group('rust')]
fmt-check:
    cargo fmt --all -- --check

# Run Clippy for all crates and targets
[group('rust')]
clippy:
    cargo clippy --workspace --all-targets -- -D warnings

# Apply Clippy fixes
[group('rust')]
clippy-fix:
    cargo clippy --workspace --all-targets --fix --allow-dirty --broken-code -- -D warnings

# Test the workspace, then the feature sets that real build targets use
[group('rust')]
test-rust:
    cargo run -p ofdb-kv --features in-memory --example in_memory
    cargo run -p file-system --example local
    cargo test --workspace --all-targets
    # Database facade backends, Device/IdP persistence, local keyring, and WebSocket sync.
    cargo test -p of-db --features native,remote,server
    cargo test -p device-service --features ofdb
    cargo test -p idp-service --features ofdb,local-private-keys
    cargo test -p storage-server --features sync
    cargo test -p ofdb-kv-client-cli --features remote,redb
    cargo test --manifest-path apps/management/src-tauri/Cargo.toml --target-dir target --lib

# Build all crates; pass --release for a release build
[group('rust')]
build *args:
    cargo build --workspace {{ args }}

# Report CRAP scores; pass --summary for totals only
[group('rust')]
crap *args:
    mkdir -p target
    # Coverage instrumentation needs more than the default test thread stack.
    RUST_MIN_STACK=16777216 cargo llvm-cov --workspace --lcov --output-path target/lcov.info
    cargo crap --workspace --lcov target/lcov.info {{ args }}

# Open the Rust coverage report
[group('rust')]
cov:
    cargo llvm-cov --workspace --open

# Build the Rust documentation
[group('rust')]
doc:
    cargo doc --workspace --no-deps

# Lint and type-check all TypeScript and Svelte, and check the documentation
[group('web')]
check-web:
    pnpm lint
    pnpm check
    pnpm check:docs

# Run the package and app test suites
[group('web')]
test-web:
    pnpm test:packages
    pnpm test:apps

# Run the browser suites of the WASM and SDK packages
[group('web')]
test-browser:
    cargo build --locked -p signaling-server
    SIGNALING_SERVER_BIN="$PWD/target/debug/signaling-server" pnpm test:browser
    # The published apps must be able to share one origin.
    pnpm --filter @ofsdk/pages run test:origin
    pnpm --filter @ofsdk/sql run test:package
    SQL_TEST_ENTRY=@ofsdk/sql/browser pnpm --filter @ofsdk/sql run test:package

# Run the net WASM tests; needs Chrome and access to public relays
[group('web')]
test-net-wasm:
    pnpm --filter @ofsdk/net exec wasm-pack test --headless --chrome ../../net/iroh-chain-wasm

# Build all apps
[group('web')]
build-apps:
    pnpm apps:build

# Run the extension acceptance tests, offline and against a real backend
[group('acceptance')]
test-extension:
    pnpm --filter @ofsdk/password-manager run test:extension
    pnpm --filter @ofsdk/password-manager run test:extension-sync

# Run native transfer, vault sync, native vault, and Logger device and sync acceptance tests
[group('acceptance')]
test-sync:
    pnpm test:native-transfer
    pnpm --filter @ofsdk/password-manager run test:sync
    pnpm --filter @ofsdk/password-manager run test:native-vault
    cargo build --locked -p signaling-server
    pnpm --filter @ofsdk/logger run test:devices
    pnpm exec portless proxy start --port 1355
    pnpm --filter @ofsdk/logger run test:sync

# Regenerate the OpenAPI contracts and clients
[group('contracts')]
openapi:
    pnpm openapi:export
    pnpm openapi

# Fail if regenerating the contracts and clients changes the checkout
[group('contracts')]
openapi-check:
    #!/usr/bin/env bash
    set -euo pipefail
    snapshot() { git status --porcelain; git diff HEAD; }
    before=$(snapshot)
    just openapi
    pnpm sdk:build
    if [ "$before" != "$(snapshot)" ]; then
      git status --short
      git --no-pager diff HEAD --stat
      echo "Generated contracts or clients are out of date. Run 'just openapi' and commit the result." >&2
      exit 1
    fi

# Run the Unified Node through Portless
[group('run')]
unified *args:
    pnpm exec portless run --name unified cargo run --locked -p unified-server -- serve {{ args }}

# Run the seeded test fixture through Portless
[group('run')]
unified-seeded *args:
    pnpm exec portless run --name unified cargo run --locked -p unified-server --features test-fixtures -- seeded {{ args }}

# Run the IdP server through Portless
[group('run')]
idp config="config/idp/config.yaml" *args:
    pnpm exec portless run --name idp cargo run -p idp-server --features cli --bin idp-server -- --config "{{ config }}" {{ args }}

# Run the Management server through Portless
[group('run')]
management config="config/management/config.yaml" *args:
    pnpm exec portless run --name management-api cargo run -p management-server --features cli --bin management-server -- --config "{{ config }}" {{ args }}

# Run the Device server through Portless
[group('run')]
device config="config/device/config.yaml" *args:
    pnpm exec portless run --name device cargo run -p device-server --features cli --bin device-server -- --config "{{ config }}" {{ args }}

# Run the Storage server through Portless
[group('run')]
storage config="config/storage/config.yaml" *args:
    pnpm exec portless run --name storage cargo run -p storage-server --features cli --bin storage-server -- --config "{{ config }}" {{ args }}
