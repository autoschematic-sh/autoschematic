package autoschematic

import "fmt"

type InvalidAddr struct {
	Addr string
}

func (e InvalidAddr) Error() string {
	return fmt.Sprintf("invalid addr: %s", e.Addr)
}
