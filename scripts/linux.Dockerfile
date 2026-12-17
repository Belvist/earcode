# Keep the glibc baseline at Debian 12 on both supported architectures.
FROM rust:1-slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc AS runner
WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs ./
COPY src/ src/
COPY ui/ ui/
ARG TARGETARCH
ENV EARAI_PORTABLE=1
# The build cache belongs to the builder. Execute the test binaries as an
# unprivileged user so read-only journal directories behave as on a host.
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,id=earai-${TARGETARCH},target=/app/target \
    cargo test --locked -j 4 --config "target.'cfg(unix)'.runner=['setpriv','--reuid=65534','--regid=65534','--clear-groups']" && \
    cargo build --release --locked -j 4 && cp target/release/earai /earai

FROM scratch AS export
COPY --from=runner /earai /earai
