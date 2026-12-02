package autoschematic

import (
	"context"
	"crypto/rand"
	"fmt"
	"net"
	"testing"

	"github.com/Microsoft/go-winio"
)

func testTransport(t *testing.T) (string, func(context.Context, string) (net.Conn, error)) {
	path := fmt.Sprintf(`\\.\pipe\autoschematic-test-%x`, rand.Text())
	return path, func(ctx context.Context, _ string) (net.Conn, error) {
		return winio.DialPipeContext(ctx, path)
	}
}

func TestNamedPipeCannotReplaceActiveListener(t *testing.T) {
	path, _ := testTransport(t)
	listener, err := listenConnector(path)
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()

	duplicate, err := listenConnector(path)
	if err == nil {
		duplicate.Close()
		t.Fatal("created a second listener for an active pipe")
	}
}
