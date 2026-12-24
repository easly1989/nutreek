# syntax=docker/dockerfile:1.7
# The Rust rewrite (rust/README.md). Build from the repository root:
#   docker build -f rust/Dockerfile -t nutreek-rust .
# With NUTREEK_USER_ID there is no sign-in: publish the port on loopback only. It needs
# NUTREEK_ENV=dev, because the image is for prod.

# --- Stage 1: Tailwind CSS bundle, as in the root Dockerfile -------------------
FROM alpine:3.24 AS tailwind-builder
RUN apk add --no-cache curl ca-certificates
WORKDIR /src
ARG TARGETARCH
ARG TAILWIND_VERSION=v3.4.17
RUN case "$TARGETARCH" in \
      amd64) TW_ARCH=x64 ;; \
      arm64) TW_ARCH=arm64 ;; \
      *) echo "unsupported arch: $TARGETARCH"; exit 1 ;; \
    esac && \
    curl -fsSL -o /usr/local/bin/tailwindcss \
      "https://github.com/tailwindlabs/tailwindcss/releases/download/${TAILWIND_VERSION}/tailwindcss-linux-${TW_ARCH}" && \
    chmod +x /usr/local/bin/tailwindcss
COPY web/tailwind ./web/tailwind
# The Go templates hold the same classes as rust/crates/nutreek-web/templates.
COPY internal/web/templates ./internal/web/templates
COPY internal/app ./internal/app
COPY internal/web/static/js ./internal/web/static/js
RUN mkdir -p internal/web/static/css && \
    tailwindcss \
      -c ./web/tailwind/tailwind.config.js \
      -i ./web/tailwind/input.css \
      -o ./internal/web/static/css/tailwind.css \
      --minify

# --- Stage 2: static musl build ------------------------------------------------
# The version of rust/rust-toolchain.toml; RUSTUP_TOOLCHAIN keeps rustup from downloading the
# components that file asks for.
FROM rust:1.99.1-alpine AS builder
ENV RUSTUP_TOOLCHAIN=1.99.1
# The C headers for the SQLite that rusqlite compiles.
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY internal/i18n/locales ./internal/i18n/locales
COPY internal/web/static ./internal/web/static
COPY --from=tailwind-builder /src/internal/web/static/css/tailwind.css ./internal/web/static/css/tailwind.css
COPY rust ./rust
RUN cd rust && cargo build --release --locked

# --- Stage 3: runtime ----------------------------------------------------------
FROM gcr.io/distroless/static:nonroot
COPY --from=builder /src/rust/target/release/nutreek /app/nutreek
ENV NUTREEK_ADDR=:8080 \
    NUTREEK_DB_PATH=/data/nutreek.db \
    NUTREEK_BACKUP_DIR=/data/backups \
    NUTREEK_ENV=prod
EXPOSE 8080
USER nonroot:nonroot
STOPSIGNAL SIGINT
ENTRYPOINT ["/app/nutreek"]
