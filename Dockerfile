# Trunk is downloaded for amd64, so both stages must match it.
FROM --platform=linux/amd64 rust:1-bookworm AS build
WORKDIR /src

ARG TRUNK_VERSION=v0.22.3
ARG TRUNK_SHA256=755255661b7742c87dcf7f966d71c5b0b36cc45ab937305f3a5d297c46f5e797
RUN curl -fsSL --retry 5 --retry-all-errors -o /tmp/trunk.tar.gz \
        "https://github.com/trunk-rs/trunk/releases/download/$TRUNK_VERSION/trunk-x86_64-unknown-linux-gnu.tar.gz" \
    && echo "$TRUNK_SHA256  /tmp/trunk.tar.gz" | sha256sum --check \
    && tar -xzf /tmp/trunk.tar.gz -C /usr/local/bin

# The image's own toolchain is used, so rust-toolchain.toml is not copied.
RUN rustup target add wasm32-unknown-unknown

COPY . .
ENV CARGO_NET_RETRY=10
RUN cargo fetch --locked
RUN cd crates/web && trunk build --release --locked
RUN cargo build --release --locked -p community-pulse-server

# Includes CA certificates, and runs as a non-root user.
FROM --platform=linux/amd64 gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/community-pulse-server /app/
COPY --from=build /src/crates/web/dist /app/web
ENV WEB_DIR=/app/web BASELINE_PATH=/tmp/baseline.json
EXPOSE 8000
CMD ["/app/community-pulse-server"]
