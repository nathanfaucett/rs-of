#!/usr/bin/env bash
# Reports every missing development prerequisite before a long build can fail on it.
set -uo pipefail
cd "$(dirname "$0")/.."
export RUSTUP_AUTO_INSTALL=0 # Report a missing toolchain instead of installing it.
missing=0

ok() { printf '  ok       %s\n' "$1"; }
bad() {
  printf '  MISSING  %-22s %s\n' "$1" "$2"
  missing=1
}
command_exists() { if command -v "$1" >/dev/null; then ok "$1"; else bad "$1" "$2"; fi; }
library_exists() { if pkg-config --exists "$1" 2>/dev/null; then ok "$1"; else bad "$1" "$2"; fi; }

echo "Toolchain"
command_exists just "https://just.systems/man/en/packages.html"
if command -v rustup >/dev/null; then
  channel=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
  if rustup toolchain list | grep -q "^$channel-" &&
    rustup target list --installed --toolchain "$channel" | grep -qx wasm32-unknown-unknown; then
    ok "rust $channel"
  else
    bad "rust $channel" "rustup toolchain install"
  fi
else
  bad rustup "https://rustup.rs"
fi

node_wanted=$(tr -d 'v \n' <.nvmrc)
node_found=$(node --version 2>/dev/null)
case "$node_found" in
  "v$node_wanted" | "v$node_wanted".*) ok "node $node_found" ;;
  *) bad "node $node_wanted" "found ${node_found:-none}; install the version in .nvmrc" ;;
esac
pnpm_wanted=$(sed -n 's/.*"packageManager": "pnpm@\([^"]*\)".*/\1/p' package.json)
pnpm_found=$(pnpm --version 2>/dev/null)
if [ "$pnpm_found" = "$pnpm_wanted" ]; then
  ok "pnpm $pnpm_found"
else
  bad "pnpm $pnpm_wanted" "found ${pnpm_found:-none}"
fi

echo "Native build"
command_exists protoc "Debian/Ubuntu: protobuf-compiler"
command_exists clang "Debian/Ubuntu: clang"
command_exists pkg-config "Debian/Ubuntu: pkg-config"
if [ "$(uname -s)" = Linux ]; then
  library_exists dbus-1 "Debian/Ubuntu: libdbus-1-dev"
  library_exists webkit2gtk-4.1 "Debian/Ubuntu: libwebkit2gtk-4.1-dev"
fi

echo "Browser tests"
browser=$(pnpm exec node -p 'require("@playwright/test").chromium.executablePath()' 2>/dev/null)
if [ -z "$browser" ] || [ ! -x "$browser" ]; then
  bad chromium "pnpm install, then: pnpm exec playwright install chromium"
elif command -v ldd >/dev/null && ldd "$browser" 2>/dev/null | grep -q 'not found'; then
  bad "chromium libraries" "pnpm exec playwright install-deps chromium"
else
  ok chromium
fi
command_exists openssl "used by the sync acceptance tests"
command_exists certutil "Debian/Ubuntu: libnss3-tools"

exit "$missing"
