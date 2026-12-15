FROM rust:1.96-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY src-tauri/Cargo.toml src-tauri/tauri.conf.json src-tauri/
COPY src-tauri/src/ src-tauri/src/
ARG CARGO_BUILD_JOBS=2
RUN --mount=type=cache,id=sakura-vrcx-crates,target=/usr/local/cargo/registry \
    cargo build --release --locked -p vrcx-0-cache-indexer

FROM debian:bookworm-slim
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /build/target/release/vrcx-0-cache-indexer /usr/local/bin/sakura-cache-indexer
COPY LICENSE NOTICE /usr/share/doc/sakura-cache-indexer/
COPY LICENSES/MIT.txt /usr/share/doc/sakura-cache-indexer/LICENSES/
USER 10001:10001
ENTRYPOINT ["sakura-cache-indexer"]
CMD ["--watch"]
