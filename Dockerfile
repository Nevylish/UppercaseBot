FROM rust:1.89-bookworm AS builder

ENV CARGO_BUILD_TARGET=x86_64-unknown-linux-musl \
    CC_x86_64_unknown_linux_musl=musl-gcc

RUN apt-get update \
    && apt-get install --no-install-recommends -y musl-tools \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add "${CARGO_BUILD_TARGET}"

WORKDIR /build

COPY Cargo.toml Cargo.lock ./
# Keep compiled dependencies in a layer independent of the bot sources.
RUN mkdir src \
    && printf 'fn main() {}\n' > src/main.rs \
    && cargo fetch --locked --target "${CARGO_BUILD_TARGET}" \
    && cargo build --locked --release --offline \
    && rm -r src "target/${CARGO_BUILD_TARGET}/release"/.fingerprint/uppercasebot-* \
    && rm -f "target/${CARGO_BUILD_TARGET}/release"/deps/uppercasebot-* \
             "target/${CARGO_BUILD_TARGET}/release"/uppercasebot \
             "target/${CARGO_BUILD_TARGET}/release"/uppercasebot.d

COPY src ./src
RUN --network=none cargo build --locked --release --offline

FROM builder AS tested
RUN --network=none cargo test --locked --release --offline

FROM scratch AS production
LABEL org.opencontainers.image.source="https://github.com/Nevylish/UppercaseBot"
ENV ENVIRONMENT=RELEASE
COPY --from=tested /build/target/x86_64-unknown-linux-musl/release/uppercasebot /usr/local/bin/uppercasebot
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/uppercasebot"]
