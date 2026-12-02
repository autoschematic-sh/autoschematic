package autoschematic

import (
	"context"
	"errors"
	"fmt"
	"os"
	"os/signal"
	"runtime/debug"
	"syscall"
	"time"

	"google.golang.org/grpc"
)

const Version = "0.14.8"

type ConnectorFactory func(name string, prefix string) (Connector, error)

// ConnectorMain parses the connector launch arguments, starts the gRPC server,
// and blocks until the process receives SIGINT or SIGTERM.
func ConnectorMain(factory ConnectorFactory) {
	if err := RunConnector(factory); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func RunConnector(factory ConnectorFactory) error {
	return runConnector(factory, os.Args[1:])
}

func runConnector(factory ConnectorFactory, args []string) (err error) {
	if len(args) < 4 {
		return fmt.Errorf("usage: <binary> <name> <prefix> <socket> <error_dump>")
	}

	name := args[0]
	prefix := args[1]
	socketPath := args[2]
	errorDump := args[3]

	defer func() {
		switch recovered := recover(); recovered {
		case nil:
		default:
			err = fmt.Errorf("connector panicked: %v\n%s", recovered, debug.Stack())
		}

		if err != nil {
			_ = os.WriteFile(errorDump, []byte(err.Error()), 0o600)
		}
	}()

	impl, err := factory(name, prefix)
	if err != nil {
		return err
	}

	server, listener, err := CreateConnectorServer(impl, socketPath)
	if err != nil {
		return err
	}
	defer func() {
		_ = listener.Close()
		_ = os.Remove(socketPath)
	}()

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	serveErr := make(chan error, 1)
	go func() {
		serveErr <- server.Serve(listener)
	}()

	select {
	case <-ctx.Done():
		stopGrpcServer(server)
		return nil
	case serveErr := <-serveErr:
		if errors.Is(serveErr, grpc.ErrServerStopped) {
			return nil
		}

		return serveErr
	}
}

func stopGrpcServer(server *grpc.Server) {
	done := make(chan struct{})
	go func() {
		server.GracefulStop()
		close(done)
	}()

	select {
	case <-done:
	case <-time.After(5 * time.Second):
		server.Stop()
		<-done
	}
}
