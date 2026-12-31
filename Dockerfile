ARG REVISION=unknown

FROM rust:1.101.0-trixie AS build-base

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

FROM build-base AS builder
RUN cargo build --locked --release \
    -p unified-server --bin unified-server \
    -p idp-server --bin idp-server --bin rewrap-signing-keys \
    -p management-server --bin management-server \
    -p device-server --bin device-server \
    -p signaling-server --bin signaling-server \
    && cargo build --locked --release -p storage-server --bin storage-server --features sync

FROM build-base AS database-builder
RUN cargo build --locked --release \
    -p idp-server --bin identity-database \
    -p device-server --bin device-database \
    -p ofdb-sql-server-cli --bin sql-server-cli \
    -p ofdb-kv-server-cli --bin kv-server-cli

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
COPY --from=builder /workspace/of/target/release/unified-server /app/run
COPY --from=builder /workspace/of/target/release/rewrap-signing-keys /app/rewrap-signing-keys
CMD ["serve"]

FROM runtime-base AS idp-server
LABEL org.opencontainers.image.title="idp-server"
COPY --from=builder /workspace/of/target/release/idp-server /app/run
COPY --from=builder /workspace/of/target/release/rewrap-signing-keys /app/rewrap-signing-keys
CMD ["serve"]

FROM runtime-base AS management-server
LABEL org.opencontainers.image.title="management-server"
COPY --from=builder /workspace/of/target/release/management-server /app/run
CMD ["serve"]

FROM runtime-base AS device-server
LABEL org.opencontainers.image.title="device-server"
COPY --from=builder /workspace/of/target/release/device-server /app/run
CMD ["serve"]

FROM runtime-base AS storage-server
LABEL org.opencontainers.image.title="storage-server"
RUN mkdir -p /app/data/replicas
COPY --from=builder /workspace/of/target/release/storage-server /app/run
CMD ["serve"]

FROM runtime-base AS identity-database
LABEL org.opencontainers.image.title="identity-database"
COPY --from=database-builder /workspace/of/target/release/identity-database /app/run

FROM runtime-base AS device-database
LABEL org.opencontainers.image.title="device-database"
COPY --from=database-builder /workspace/of/target/release/device-database /app/run

FROM runtime-base AS ofdb-sql-server
LABEL org.opencontainers.image.title="ofdb-sql-server"
ENV OFDB_DATA=/app/data/ofdb.redb
VOLUME ["/app/data"]
EXPOSE 8081
COPY --from=database-builder /workspace/of/target/release/sql-server-cli /app/run

FROM runtime-base AS ofdb-kv-server
LABEL org.opencontainers.image.title="ofdb-kv-server"
ENV OFDB_DATA=/app/data/ofdb.redb
VOLUME ["/app/data"]
EXPOSE 8080
COPY --from=database-builder /workspace/of/target/release/kv-server-cli /app/run

FROM runtime-base AS signaling-server
LABEL org.opencontainers.image.title="signaling-server"
ENV PORT=8080
EXPOSE 8080
COPY --from=builder /workspace/of/target/release/signaling-server /app/run
CMD []
