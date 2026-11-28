FROM rust:1.89-bookworm AS builder
WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --locked --release

FROM debian:bookworm-slim
COPY --from=builder /build/target/release/uppercasebot /usr/local/bin/uppercasebot
ENV ENVIRONMENT=RELEASE
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/uppercasebot"]
