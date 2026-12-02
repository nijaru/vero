// Focused check of Go's bufio.Scanner byte-view contract, not the event host.
package main

import (
	"bufio"
	"strings"
)

func main() {
	var scratch [3]byte // one two-byte line plus its separator
	scanner := bufio.NewScanner(strings.NewReader("!x\nay\n"))
	scanner.Buffer(scratch[:], len(scratch))
	if !scanner.Scan() {
		panic("missing first event")
	}
	raw := scanner.Bytes()
	if string(raw) != "!x" {
		panic("wrong first event")
	}
	marker, size := raw[0], len(raw)
	owned := scanner.Text()

	if !scanner.Scan() || string(scanner.Bytes()) != "ay" {
		panic("missing second event")
	}
	if marker != '!' || size != 2 || owned != "!x" || string(raw) != "ay" {
		panic("unexpected receipt, snapshot or scratch reuse")
	}
	if scanner.Scan() || scanner.Err() != nil {
		panic("unexpected extra event or read failure")
	}
}
