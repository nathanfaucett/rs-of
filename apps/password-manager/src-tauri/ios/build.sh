#!/bin/sh
set -eu
cd "$SRCROOT/../../ios"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="$DERIVED_FILE_DIR/rust"
set --
for arch in $ARCHS; do
  case "$PLATFORM_NAME-$arch" in
    iphoneos-arm64) target=aarch64-apple-ios ;;
    iphonesimulator-arm64) target=aarch64-apple-ios-sim ;;
    iphonesimulator-x86_64) target=x86_64-apple-ios ;;
    *) exit 1 ;;
  esac
  cargo build --locked --release --target "$target"
  set -- "$@" "$CARGO_TARGET_DIR/$target/release/libios_autofill.a"
done
xcrun lipo -create "$@" -output "$DERIVED_FILE_DIR/libios_autofill.a"
