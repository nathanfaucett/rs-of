ARG RUST_VERSION
FROM rust:${RUST_VERSION}-trixie AS rust
FROM node:26-trixie

LABEL org.opencontainers.image.source="https://github.com/nathanfaucett/rs-of"

ENV CARGO_HOME=/usr/local/cargo \
    RUSTUP_HOME=/usr/local/rustup \
    PATH=/usr/local/cargo/bin:${PATH}

COPY --from=rust /usr/local/cargo /usr/local/cargo
COPY --from=rust /usr/local/rustup /usr/local/rustup

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
    build-essential \
    clang \
    file \
    libdbus-1-dev \
    libgtk-3-dev \
    libnss3-tools \
    libprotobuf-dev \
    librsvg2-dev \
    libayatana-appindicator3-dev \
    libwebkit2gtk-4.1-dev \
    libxdo-dev \
    openjdk-21-jdk-headless \
    openssl \
    pkg-config \
    protobuf-compiler \
    python3 \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add rustfmt clippy llvm-tools-preview \
    && rustup target add wasm32-unknown-unknown

RUN cargo install just --locked \
    && cargo install cargo-llvm-cov --locked \
    && cargo install cargo-crap --locked \
    && cargo install cargo-hack --locked \
    && cargo install wasm-pack --version 0.15.2 --locked

ARG PNPM_PACKAGE
RUN npm install --global "${PNPM_PACKAGE}"

ARG PLAYWRIGHT_VERSION
RUN npx --yes "playwright@${PLAYWRIGHT_VERSION}" install-deps chromium \
    && rm -rf /var/lib/apt/lists/*
