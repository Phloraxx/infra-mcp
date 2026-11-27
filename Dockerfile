FROM rust:1.99-bookworm AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY apps ./apps
COPY scripts ./scripts
RUN cargo build --release --locked -p infra-gateway

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /data --uid 10001 infra
COPY --from=builder /src/target/release/infra-gateway /usr/local/bin/infra-gateway
USER infra
WORKDIR /data
ENV INFRA_GATEWAY_BIND=0.0.0.0:8080
ENV INFRA_DB_PATH=/data/infra-v2.db
ENV INFRA_DASHBOARD_AUTH_FILE=/data/owner-auth.json
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8080/healthz || exit 1
CMD ["infra-gateway"]
