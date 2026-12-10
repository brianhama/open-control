# syntax=docker/dockerfile:1
FROM rust:1.100.0-slim-bookworm AS build

RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential perl pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/build/target \
    cargo build --locked --release -p director -p c4-drivers --bins \
    && cargo build --locked --release --manifest-path crates/c4-jit-worker/Cargo.toml --target-dir target/jit \
    && mkdir /out \
    && cp target/release/director target/release/c4-driver-worker \
        target/jit/release/c4-driver-worker-jit /out/

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libgcc-s1 \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 director \
    && useradd --uid 10001 --gid director --no-create-home \
        --home-dir /var/lib/opencontrol --shell /usr/sbin/nologin director \
    && install -d -m 0700 -o director -g director /var/lib/opencontrol

COPY --from=build /out/ /usr/local/bin/

USER director:director
WORKDIR /var/lib/opencontrol
VOLUME ["/var/lib/opencontrol"]
EXPOSE 15020
STOPSIGNAL SIGINT
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/15020"]
ENTRYPOINT ["/usr/local/bin/director"]
CMD ["serve", "--listen", "0.0.0.0:15020"]
