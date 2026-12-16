# ==============================================================================
# Multi-Arch Dockerfile for ALR (Autonomous Learning Runtime)
# Supports: linux/amd64 (x86_64) and linux/arm64 (ARM64 / aarch64)
# (Raspberry Pi 4/5, AWS Graviton, Apple Silicon, Oracle Cloud Ampere A1)
# ==============================================================================

# Build Stage
FROM rust:1.98-slim-bookworm AS builder

WORKDIR /usr/src/alr

# Install essential compilation tools for native SQLite and Rust crates
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    pkg-config \
    libssl-dev \
    git \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Copy workspace manifest, lockfile and sources
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY data/kit_jev_100.json data/
COPY static/ static/
COPY examples/kit-jev/apps/ examples/kit-jev/apps/
COPY examples/kit-jev/shared/ examples/kit-jev/shared/

# Build ALR release binary against the committed lockfile (pass --build-arg CARGO_FEATURE_FLAGS="--no-default-features" for zero-ONNX minimal image)
ARG CARGO_FEATURE_FLAGS=""
RUN cargo build --release --locked -p alr-cli --bin alr ${CARGO_FEATURE_FLAGS}

# Node runtime for the 100 Kit JEV apps embedded in the Playground.
FROM node:22-bookworm-slim AS node-runtime

# Runtime Stage
FROM debian:bookworm-slim

RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    tzdata \
    libstdc++6 \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Run as an unprivileged user; /app must stay writable for the SQLite state file.
RUN useradd --system --create-home --uid 10001 alr \
    && mkdir -p /app/data \
    && chown -R alr:alr /app

# Copy binary from builder stage
COPY --from=builder /usr/src/alr/target/release/alr /usr/local/bin/alr

# Node 22 runs the embedded Kit JEV apps inside the Playground.
COPY --from=node-runtime /usr/local/bin/node /usr/local/bin/node

# Copy the Kit JEV app sources (17 interactive works + shared model frontends).
COPY --chown=alr:alr examples/kit-jev/apps/ ./examples/kit-jev/apps/
COPY --chown=alr:alr examples/kit-jev/shared/ ./examples/kit-jev/shared/

# Copy static frontend assets and documentation
COPY --chown=alr:alr static/ ./static/
COPY --chown=alr:alr docs/ ./docs/

USER alr

# Default environment configuration
ENV PORT=3000
ENV RUST_LOG=info
# Inside the container the server binds 0.0.0.0; compose exposes 127.0.0.1 only.
ENV ALR_BIND_HOST=0.0.0.0

# Expose ports:
# 3000: Playground & JEV System 1 API (/v1/systemone)
# 3001: Sales Call Copilot
# 3800: Quantitative Trading Desk
# 4000: MCP Server (Model Context Protocol)
EXPOSE 3000 3001 3800 4000

# Healthcheck targeting the Playground / System 1 API
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD curl -f http://127.0.0.1:3000/health || exit 1

# Default execution: run the Universal Playground and TypeSafe JEV System 1 API
CMD ["alr", "playground", "--port", "3000"]
