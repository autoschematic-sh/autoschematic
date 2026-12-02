//go:build unix

package autoschematic

import "net"

func listenConnector(path string) (net.Listener, error) {
	return net.Listen("unix", path)
}
