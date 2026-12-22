# syntax=docker/dockerfile:1.7

# --- Stage 1: Tailwind CSS bundle --------------------------------------------
# Pinned to v3.4.17 (see the Makefile for the same reason: v4 changed the
# CLI/config, input.css/tailwind.config.js are v3 syntax).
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
    curl -sSL -o /usr/local/bin/tailwindcss \
      "https://github.com/tailwindlabs/tailwindcss/releases/download/${TAILWIND_VERSION}/tailwindcss-linux-${TW_ARCH}" && \
    chmod +x /usr/local/bin/tailwindcss
COPY web/tailwind ./web/tailwind
COPY internal/web/templates ./internal/web/templates
COPY internal/app ./internal/app
# The scripts too: tailwind.config.js reads them, and a class used only there (the
# day swipe hint) is left out of the bundle when they are missing.
COPY internal/web/static/js ./internal/web/static/js
RUN mkdir -p internal/web/static/css && \
    tailwindcss \
      -c ./web/tailwind/tailwind.config.js \
      -i ./web/tailwind/input.css \
      -o ./internal/web/static/css/tailwind.css \
      --minify

# --- Stage 2: Go build -------------------------------------------------------
FROM golang:1.27-alpine AS go-builder
WORKDIR /src
ENV CGO_ENABLED=0 GOFLAGS=-trimpath
COPY go.mod go.sum ./
RUN go mod download
COPY . .
# Override the CSS from the tailwind-builder: any local source in the
# context was already excluded by .dockerignore, so this COPY is the only
# authoritative source of tailwind.css for the Go embed.
COPY --from=tailwind-builder /src/internal/web/static/css/tailwind.css ./internal/web/static/css/tailwind.css
ARG VERSION=dev
# DEMO=1 builds the public demo (#137, docs/demo.md); empty = the normal app.
ARG DEMO=
RUN tags=""; if [ "$DEMO" = "1" ]; then tags="-tags demo"; fi; \
    go build $tags -ldflags="-s -w -X main.version=${VERSION}" -o /out/nutreek ./cmd/nutreek
# distroless has no shell to mkdir/chown: /data is made here and copied with the
# runtime user's ownership, so SQLite can write there without a volume (the demo).
RUN mkdir -p /out/data

# --- Stage 3: runtime --------------------------------------------------------
FROM gcr.io/distroless/static:nonroot
WORKDIR /app
COPY --from=go-builder /out/nutreek /app/nutreek
COPY --from=go-builder --chown=65532:65532 /out/data /data
ENV NUTREEK_ADDR=:8080 \
    NUTREEK_DB_PATH=/data/nutreek.db \
    NUTREEK_BACKUP_DIR=/data/backups \
    NUTREEK_ENV=prod
EXPOSE 8080
USER nonroot:nonroot
VOLUME ["/data"]
ENTRYPOINT ["/app/nutreek"]
