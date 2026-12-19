# syntax=docker/dockerfile:1
FROM rust:1.92-trixie AS build
WORKDIR /app
RUN apt-get update && apt-get install -y protobuf-compiler

# Use the same workspace and lockfile as CI. Cargo reads every member's
# manifest, but only the server and its dependencies need full sources.
COPY Cargo.toml Cargo.lock ./
COPY autoschematic/Cargo.toml autoschematic/Cargo.toml
COPY autoschematic-lsp/Cargo.toml autoschematic-lsp/Cargo.toml
COPY autoschematic-lsp/src/ autoschematic-lsp/src/
COPY autoschematic-macros/ autoschematic-macros/
COPY autoschematic-core/ autoschematic-core/
COPY autoschematic-server/ autoschematic-server/

ARG TARGETPLATFORM
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target,id=autoschematic-server-${TARGETPLATFORM} \
    cargo build --locked --release -p autoschematic-server && \
    cp target/release/autoschematic-server /app/autoschematic-server-bin

FROM rust:1.92-slim-trixie AS app
RUN apt-get update && apt-get install -y \
    ca-certificates \
    libssl3 \
    libssl-dev \
    pkg-config \
    protobuf-compiler \
    # python3.11 \ 
    # python3-pip \ 
    # libpython3.11-dev \
    && rm -rf /var/lib/apt/lists/*

COPY --from=build /app/autoschematic-server-bin /app/autoschematic-server
EXPOSE 8080
WORKDIR /app
CMD ["/app/autoschematic-server"]
