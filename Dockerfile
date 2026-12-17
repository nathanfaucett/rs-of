ARG REVISION=unknown

FROM rust:1.100-trixie AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
    clang \
    libdbus-1-dev \
    libprotobuf-dev \
    pkg-config \
    protobuf-compiler \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /workspace/of
COPY . .
RUN cargo build --locked --release \
    -p unified-server --bin unified-server \
    -p idp-server --bin idp-server \
    -p management-server --bin management-server \
    -p device-server --bin device-server \
    -p signaling-server --bin signaling-server \
    && cargo build --locked --release -p storage-server --bin storage-server --features sync

FROM debian:trixie-slim AS runtime-base
ARG REVISION
LABEL org.opencontainers.image.source="https://github.com/nathanfaucett/rs-of" \
    org.opencontainers.image.licenses="MIT OR Apache-2.0" \
    org.opencontainers.image.revision="${REVISION}"

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libdbus-1-3 \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /app/data \
    && chown 65532:65532 /app/data \
    && chmod 0700 /app/data

WORKDIR /app
USER 65532:65532
ENTRYPOINT ["/app/run"]

FROM runtime-base AS unified-server
LABEL org.opencontainers.image.title="unified-server"
COPY config/unified/config.yaml /app/config.yaml
COPY --from=builder /workspace/of/target/release/unified-server /app/run
CMD ["-c", "/app/config.yaml", "serve"]

FROM runtime-base AS idp-server
LABEL org.opencontainers.image.title="idp-server"
COPY config/container/idp.yaml /app/config.yaml
COPY --from=builder /workspace/of/target/release/idp-server /app/run
CMD ["-c", "/app/config.yaml", "serve"]

FROM runtime-base AS management-server
LABEL org.opencontainers.image.title="management-server"
COPY config/container/management.yaml /app/config.yaml
COPY --from=builder /workspace/of/target/release/management-server /app/run
CMD ["-c", "/app/config.yaml", "serve"]

FROM runtime-base AS device-server
LABEL org.opencontainers.image.title="device-server"
COPY config/container/device.yaml /app/config.yaml
COPY --from=builder /workspace/of/target/release/device-server /app/run
CMD ["-c", "/app/config.yaml", "serve"]

FROM runtime-base AS storage-server
LABEL org.opencontainers.image.title="storage-server"
RUN mkdir -p /app/data/replicas
COPY config/container/storage.yaml /app/config.yaml
COPY --from=builder /workspace/of/target/release/storage-server /app/run
CMD ["-c", "/app/config.yaml", "serve"]

FROM runtime-base AS signaling-server
LABEL org.opencontainers.image.title="signaling-server"
ENV PORT=8080
EXPOSE 8080
COPY --from=builder /workspace/of/target/release/signaling-server /app/run
CMD []
