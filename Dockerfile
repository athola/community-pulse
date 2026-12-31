# Trunk is downloaded for amd64, so both stages must match it.
FROM --platform=linux/amd64 rust:1.101.0-trixie@sha256:5acc77a1b13f4770295cabb9bec92ad15fea1f773af2e468a26af954b2fb31be AS build
WORKDIR /src

COPY crates/web/install-trunk.sh /tmp/
RUN /tmp/install-trunk.sh /usr/local/bin

# The image's own toolchain is used, so rust-toolchain.toml is not copied.
RUN rustup target add wasm32-unknown-unknown

COPY . .
ENV CARGO_NET_RETRY=10
RUN cargo fetch --locked
RUN cd crates/web && trunk build --release --locked
RUN cargo build --release --locked -p community-pulse-server

# Includes CA certificates, and runs as a non-root user.
FROM --platform=linux/amd64 gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
COPY --from=build /src/target/release/community-pulse-server /app/
COPY --from=build /src/crates/web/dist /app/web
ENV WEB_DIR=/app/web BASELINE_PATH=/tmp/baseline.json
EXPOSE 8000
CMD ["/app/community-pulse-server"]
