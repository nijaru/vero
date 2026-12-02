// Exact acceptance and completion control, not a replacement for the report application.
package main

import (
	"bufio"
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
)

var writeRefused = errors.New("injected write refusal")
var flushRefused = errors.New("injected flush refusal before downstream flush")

// Fault at the offer boundary: accept a prefix into the live destination,
// then refuse in that same call. A cut equal to len(p) still returns an error.
type prefixRefusal struct {
	writer   io.Writer
	cut      int
	attempts int
}

func (w *prefixRefusal) Write(p []byte) (int, error) {
	w.attempts++
	if w.attempts == 1 {
		n, err := w.writer.Write(p[:w.cut])
		if err != nil {
			return n, err
		}
		return n, writeRefused
	}
	return w.writer.Write(p)
}

func check(ok bool) {
	if !ok {
		panic("delivery invariant failed")
	}
}

func checkFile(encoded []byte, cut int) {
	file, err := os.CreateTemp("", "report-*.txt")
	if err != nil {
		panic(err)
	}
	defer os.Remove(file.Name())
	defer file.Close()

	buffer := bufio.NewWriterSize(file, 64)
	writer := prefixRefusal{writer: buffer, cut: cut}
	n, err := writer.Write(encoded)
	check(n == cut && err == writeRefused && buffer.Buffered() == cut)
	sent := n
	if sent < len(encoded) {
		n, err = writer.Write(encoded[sent:])
		check(err == nil)
		sent += n
	}
	check(sent == len(encoded) && buffer.Buffered() == sent)
	info, err := file.Stat()
	check(err == nil && info.Size() == 0)

	flushCalls := 0
	flush := func() error {
		flushCalls++
		if flushCalls == 1 {
			return flushRefused
		}
		return buffer.Flush()
	}
	attempts := writer.attempts
	check(flush() == flushRefused && buffer.Buffered() == sent)
	check(flush() == nil && buffer.Buffered() == 0 && flushCalls == 2)
	check(writer.attempts == attempts)
	out, err := os.ReadFile(file.Name())
	check(err == nil && bytes.Equal(out, encoded))
}

func checkStickyFlush(encoded []byte) {
	var output bytes.Buffer
	writer := prefixRefusal{writer: &output, cut: 11}
	buffer := bufio.NewWriterSize(&writer, 64)
	n, err := buffer.Write(encoded)
	check(n == len(encoded) && err == nil)
	check(buffer.Flush() == writeRefused && buffer.Buffered() == len(encoded)-11)
	check(buffer.Flush() == writeRefused && writer.attempts == 1)
	check(bytes.Equal(output.Bytes(), encoded[:11]))
}

func main() {
	var storage [64]byte
	encoded := fmt.Appendf(storage[:0], "count: %d\nsum: %d\n", 1, 25)
	check(string(encoded) == "count: 1\nsum: 25\n")
	checkFile(encoded, 11)
	checkFile(encoded, len(encoded))
	checkStickyFlush(encoded)
	fmt.Println("PASS: accepted prefix, full acceptance with error, separate retryable and sticky flushes")
}
