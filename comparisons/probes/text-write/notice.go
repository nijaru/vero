package main

import (
	"errors"
	"fmt"
)

var refused = errors.New("refusal 19")

type port struct {
	prefix [2]byte
	offers int
}

func (p *port) Write(b []byte) (int, error) {
	p.offers++
	if p.offers != 1 || string(b) != "[é] 0x0a" {
		panic("expected one offer, after formatting the full notice")
	}
	return copy(p.prefix[:], b), refused
}

type notice struct {
	label     string
	pastLabel *bool
}

func (n notice) Format(s fmt.State, verb rune) {
	fmt.Fprintf(s, "[%s", n.label)
	*n.pastLabel = true
	fmt.Fprint(s, "] 0x0a")
}

func main() {
	p := &port{}
	pastLabel := false
	n, err := fmt.Fprintf(p, "%v", notice{"é", &pastLabel})
	if n != 2 || err != refused || string(p.prefix[:]) != "[\xc3" || p.offers != 1 || !pastLabel {
		panic("unexpected refusal, prefix, or formatting order")
	}
}
