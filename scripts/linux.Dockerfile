FROM rust:1-slim AS runner
WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs ./
COPY src/ src/
COPY ui/ ui/
ARG TARGETARCH
ENV EARAI_PORTABLE=1
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,id=earai-${TARGETARCH},target=/app/target cargo test --locked -j 4 && cargo build --release --locked -j 4 && cp target/release/earai /earai

FROM scratch AS export
COPY --from=runner /earai /earai
