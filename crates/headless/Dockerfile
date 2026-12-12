FROM rust:1.96-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang libclang-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY src-tauri/Cargo.toml src-tauri/tauri.conf.json src-tauri/
COPY src-tauri/src/ src-tauri/src/
COPY src/localization/ src/localization/
RUN cargo build --release --locked -p vrcx-0-headless --features vrcx-0-platform/sakura-build

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 -m 0700 /data
COPY --from=build /build/target/release/vrcx-0-headless /usr/local/bin/sakura-collector
COPY LICENSE NOTICE /usr/share/doc/sakura-collector/
COPY LICENSES/MIT.txt /usr/share/doc/sakura-collector/LICENSES/
COPY crates/vrchat-location/LICENSE-* /usr/share/doc/sakura-collector/crates/vrchat-location/
COPY crates/vrchat-output-log/LICENSE-* /usr/share/doc/sakura-collector/crates/vrchat-output-log/
ENV VRCX_COLLECTOR_DATA_DIR=/data
USER 10001:10001
HEALTHCHECK --interval=30s --timeout=5s --start-period=90s --retries=3 \
    CMD ["sakura-collector", "--collector", "--health"]
ENTRYPOINT ["sakura-collector", "--collector"]
