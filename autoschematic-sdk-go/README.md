# Autoschematic Go SDK

Implement Autoschematic connectors in Go using the same gRPC protocol as the
Rust, Python, and TypeScript SDKs. Requires Go 1.24 or newer. The CLI and SDK use Unix sockets on Unix and local named pipes on Windows.

Embed `autoschematic.BaseConnector` and implement `Filter`, `List`, `Get`, `Plan`,
and `OpExec`. Start the process with `autoschematic.ConnectorMain(factory)`;
the factory receives the configured connector name and resource prefix.
`BaseConnector` provides optional API defaults, including byte equality and
identity address translation. Override these when your provider needs semantic
equality or physical address mapping. See `examples/dummy_connector`.

Configure a local connector with:

```ron
Connector(
    shortname: "digitalocean",
    spec: GoLocal(
        root: "../connector-dev/autoschematic-connector-digitalocean",
        path: ".",
    ),
)
```

`root` is optional and selects the Go module directory with `go -C`.
Paths are resolved from the infrastructure repository root. `path` is the
package or Go source file passed to `go run`. The optional `go` field selects
an alternate Go executable; the default is `go` on PATH. GoLocal uses gRPC.
The connector inherits the process environment and configured connector env.

For development against a sibling Autoschematic checkout, a connector module
can use:

```go
replace github.com/autoschematic-sh/autoschematic/autoschematic-sdk-go => ../../autoschematic/autoschematic-sdk-go
```

The launcher handles SIGINT/SIGTERM and writes startup errors to the error-dump
path supplied by Autoschematic. RPC errors return gRPC Internal status; an empty
Plan current/desired payload represents absence, as specified by connector.proto.
The launch endpoint must be unused. On Windows the CLI generates a `\\.\pipe\autoschematic-…` name, and the Go listener grants access to the current Windows user.

Run `go test -race ./...` and `go vet ./...` in this directory.
Generated protobuf bindings are checked in. To regenerate, install
`google.golang.org/protobuf/cmd/protoc-gen-go@v1.36.11` and
`google.golang.org/grpc/cmd/protoc-gen-go-grpc@v1.6.1` with `go install`, put
those binaries on PATH, and run `scripts/gen_proto.sh` (requires protoc).
The shared schema is `../autoschematic-core/proto/connector.proto`.
