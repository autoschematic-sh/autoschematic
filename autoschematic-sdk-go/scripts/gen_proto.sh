#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

OUT_DIR=./generated/connectorpb
mkdir -p "$OUT_DIR"
GO_PKG='Mconnector.proto=github.com/autoschematic-sh/autoschematic/autoschematic-sdk-go/generated/connectorpb;connectorpb'

protoc \
    --go_out="$OUT_DIR" \
    --go_opt=paths=source_relative \
    --go_opt="$GO_PKG" \
    --go-grpc_out="$OUT_DIR" \
    --go-grpc_opt=paths=source_relative \
    --go-grpc_opt="$GO_PKG" \
    -I ../autoschematic-core/proto/ \
    connector.proto
