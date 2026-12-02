//go:build unix

package autoschematic

import (
	"context"
	"net"
	"path/filepath"
	"testing"
)

func testTransport(t *testing.T) (string, func(context.Context, string) (net.Conn, error)) {
	path := filepath.Join(t.TempDir(), "connector.sock")
	return path, func(ctx context.Context, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "unix", path)
	}
}
