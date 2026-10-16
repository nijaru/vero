package main

import (
	"errors"
	"fmt"
	"io"
)

var (
	errRefused = errors.New("Refused")
	errNoSpace = errors.New("NoSpace")
	errFlush   = errors.New("Downstream")
)

// ProgressWriter follows the specimen's short-OK protocol. Its call shape is
// Go's familiar (n, err), but unlike io.Writer it permits a short write with nil
// error. A distinct method name prevents accidental io.Writer conformance.
type ProgressWriter interface {
	WriteSome([]byte) (int, error)
}

type Writer interface {
	ProgressWriter
	Flush() error
}

// Go's (n, err) convention already represents an Err that accepts a prefix.
func writeAll(w ProgressWriter, input []byte) (int, error) {
	done := 0
	for done < len(input) {
		n, err := w.WriteSome(input[done:])
		if n < 0 || n > len(input)-done {
			return done, errors.New("invalid writer progress")
		}
		done += n
		if err != nil {
			return done, err
		}
		if n == 0 {
			return done, io.ErrNoProgress
		}
	}
	return done, nil
}

type Memory struct {
	storage       []byte
	written       int
	allowance     int // -1 means unlimited; zero triggers a one-shot error
	flushFailures int
	flushes       int
}

func newMemory(storage []byte, allowance, flushFailures int) *Memory {
	return &Memory{storage: storage, allowance: allowance, flushFailures: flushFailures}
}
func (m *Memory) WriteSome(input []byte) (int, error) {
	if len(input) == 0 {
		return 0, nil
	}
	if m.allowance == 0 {
		m.allowance = -1
		return 0, errRefused
	}
	n := min(len(input), len(m.storage)-m.written)
	if m.allowance > 0 {
		n = min(n, m.allowance)
	}
	if n == 0 {
		return 0, errNoSpace
	}
	copy(m.storage[m.written:], input[:n])
	m.written += n
	if m.allowance > 0 {
		m.allowance -= n
	}
	return n, nil
}
func (m *Memory) Flush() error {
	m.flushes++
	if m.flushFailures > 0 {
		m.flushFailures--
		return errFlush
	}
	return nil
}
func (m *Memory) Output() Numbers { return Numbers(m.storage[:m.written]) }

type PrefixError struct {
	Writer
	armed bool
}

func (p *PrefixError) WriteSome(input []byte) (int, error) {
	if p.armed && len(input) > 0 {
		p.armed = false
		n, err := p.Writer.WriteSome(input[:1])
		if err != nil {
			return n, err
		}
		return n, errRefused
	}
	return p.Writer.WriteSome(input)
}

type DrainError struct {
	Accepted int
	Err      error
}

func (e *DrainError) Error() string { return fmt.Sprintf("drain after %d: %v", e.Accepted, e.Err) }
func (e *DrainError) Unwrap() error { return e.Err }

type Buffered struct {
	sink    Writer
	bytes   [2]byte
	pending int
}

func newBuffered(sink Writer) *Buffered { return &Buffered{sink: sink} }
func (b *Buffered) drain() error {
	sent, err := writeAll(b.sink, b.bytes[:b.pending])
	copy(b.bytes[:], b.bytes[sent:b.pending])
	b.pending -= sent
	if err != nil {
		return &DrainError{sent, err}
	}
	return nil
}
func (b *Buffered) WriteSome(input []byte) (int, error) {
	if len(input) == 0 {
		return 0, nil
	}
	if b.pending == len(b.bytes) {
		if err := b.drain(); err != nil {
			// Drain progress refers to OLD pending bytes, not this input.
			return 0, err
		}
	}
	n := copy(b.bytes[b.pending:], input)
	b.pending += n
	return n, nil
}
func (b *Buffered) Flush() error {
	if err := b.drain(); err != nil {
		return err
	}
	// An empty buffer still owes downstream completion, including on retry.
	return b.sink.Flush()
}
func (b *Buffered) Pending() Numbers { return Numbers(b.bytes[:b.pending]) }

type FinishError struct {
	Output *Buffered
	Err    error
}

func (e *FinishError) Error() string { return "completion: " + e.Err.Error() }
func (e *FinishError) Unwrap() error { return e.Err }
func (b *Buffered) IntoFlushed() (Writer, error) {
	if err := b.Flush(); err != nil {
		return nil, &FinishError{b, err}
	}
	sink := b.sink
	b.sink = nil
	return sink, nil
}

type BodyError struct{ Err error }

func (e *BodyError) Error() string { return "body: " + e.Err.Error() }
func (e *BodyError) Unwrap() error { return e.Err }

type Completed[T any] struct {
	Value T
	Sink  Writer
}

// dispose is explicit: Go has neither affine values nor deterministic Drop.
// A resource-bearing success requires its cleanup callback on completion failure.
// On body error no success is transferred: the body must clean up partial values.
func withBuffer[T any](output *Buffered, body func(*Buffered) (T, error), dispose func(T)) (Completed[T], error) {
	value, err := body(output)
	if err != nil {
		output.pending, output.sink = 0, nil // discard, never flush on body failure
		return Completed[T]{}, &BodyError{err}
	}
	sink, err := output.IntoFlushed()
	if err != nil {
		if dispose != nil {
			dispose(value)
		}
		return Completed[T]{}, err
	}
	return Completed[T]{value, sink}, nil
}
