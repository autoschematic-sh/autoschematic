# Autoschematic Go SDK

Build Autoschematic connectors in Go. The SDK requires Go 1.24 or newer and
serves gRPC over Unix sockets on Unix and named pipes on Windows.

## Run a connector from GitHub

Add a `GoRemote` connector to your prefix in `autoschematic.ron`.

```ron
Connector(
    shortname: "widgets",
    spec: GoRemote(
        package: "github.com/example/widget-connector/cmd/widgets@v1.2.3",
    ),
)
```

Use the import path of the connector’s `main` package. The suffix can be a Go
module version, branch, or commit. If you omit it, Autoschematic uses `@latest`.
Pin a version or commit for repeatable runs.

Autoschematic runs `go run package@version` when the connector starts. Go
downloads and caches the module using its usual settings, including `GOPRIVATE`
for private repositories. There’s no separate install step. Set `go` to use a
different Go executable. [Go command reference](https://pkg.go.dev/cmd/go#hdr-Compile_and_run_Go_program)

## Run a connector from a checkout

```ron
Connector(
    shortname: "widgets",
    spec: GoLocal(
        root: "../widget-connector",
        path: "./cmd/widgets",
    ),
)
```

`root` is the Go module directory, relative to the infrastructure repository.
`path` is the package directory or `.go` file to run from there. If you omit
`root`, `path` is relative to the infrastructure repository. Both `GoLocal` and
`GoRemote` use `go` from `PATH` by default and pass the configured connector
environment to the process.

## Write a connector

Embed `autoschematic.BaseConnector` and implement `Filter`, `List`, `Get`, `Plan`,
and `OpExec`. Call `autoschematic.ConnectorMain` with a factory that takes the
configured connector name and resource prefix. The base connector compares
resources byte for byte and passes addresses through unchanged. Override those
methods if your provider needs different behavior. [Working example](examples/dummy_connector/main.go)

For SDK development, add a `replace` directive to the connector’s `go.mod`
pointing at your SDK checkout.

```go
replace github.com/autoschematic-sh/autoschematic/autoschematic-sdk-go => ../autoschematic/autoschematic-sdk-go
```

## Develop the SDK

Run `go test -race ./...` and `go vet ./...` from this directory. To regenerate
the checked-in bindings, install `protoc` and both Go plugins, put them on `PATH`,
and run `scripts/gen_proto.sh`. [Shared protobuf schema](../autoschematic-core/proto/connector.proto)

```sh
go install google.golang.org/protobuf/cmd/protoc-gen-go@v1.36.11
go install google.golang.org/grpc/cmd/protoc-gen-go-grpc@v1.6.1
```
