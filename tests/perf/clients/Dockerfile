# The same Rust and Debian as in the image of the server
FROM rust:1.95-trixie AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN --mount=type=cache,target=/usr/local/cargo/registry cargo build --release --locked

# It has `cat`: perftrackerlib reads /proc of the client to measure the load of the Docker host
FROM debian:trixie-slim
COPY --from=builder /src/target/release/pt-clients /pt-clients
USER 1000
ENTRYPOINT ["/pt-clients"]
