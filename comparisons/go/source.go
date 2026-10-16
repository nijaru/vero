package main

import "errors"

var (
	errNoBuffer    = errors.New("NoBuffer")
	errTooLong     = errors.New("TooLong")
	errTruncated   = errors.New("Truncated")
	errWrongLength = errors.New("WrongLength")
)

// Pool is a single-threaded, single-slot resource protocol, not a borrow checker.
// Clients must neither copy leases by value nor access released views.
type Pool[T any] struct {
	free               T
	available, closed  bool
	checkouts, returns int
}

func newPool[T any](item T) *Pool[T] { return &Pool[T]{free: item, available: true} }

func (p *Pool[T]) Checkout() (*Lease[T], error) {
	if p.closed || !p.available {
		return nil, errNoBuffer
	}
	item := p.free
	var zero T
	p.free, p.available = zero, false
	p.checkouts++
	return &Lease[T]{pool: p, item: item, live: true}, nil
}
func (p *Pool[T]) Close() {
	if !p.available || p.closed {
		panic("closing an occupied or closed pool")
	}
	var zero T
	p.free, p.available, p.closed = zero, false, true
}

type Lease[T any] struct {
	pool *Pool[T]
	item T
	live bool
}

func (l *Lease[T]) Get() T {
	if !l.live {
		panic("released lease")
	}
	return l.item
}
func (l *Lease[T]) Release() {
	if !l.live {
		panic("double release")
	}
	l.pool.free, l.pool.available = l.item, true
	l.pool.returns++
	var zero T
	l.item, l.live = zero, false
}

// Message and Source deliberately do not encode a lending family. They allow a
// generic selected item to escape, but explicit Release governs its validity.
type Message interface {
	Decode() (Record, error)
	Release()
}
type Source[I Message] interface {
	Next() (I, bool, error)
}
type Record struct {
	Kind, Value byte
	Payload     View
}

func decode(payload View) (Record, error) {
	if payload.Len() != 2 {
		return Record{}, errWrongLength
	}
	return Record{payload.At(0), payload.At(1), payload}, nil
}

type Frame struct {
	lease  *Lease[[]byte]
	length int
}

func (f *Frame) Decode() (Record, error) { return decode(View{f.lease.Get()[:f.length]}) }
func (f *Frame) Release()                { f.lease.Release() }

type Framed struct {
	input          []byte
	cursor, frames int
	pool           *Pool[[]byte]
}

func (s *Framed) Next() (*Frame, bool, error) {
	if s.cursor == len(s.input) {
		return nil, false, nil
	}
	length := int(s.input[s.cursor])
	s.cursor++
	lease, err := s.pool.Checkout()
	if err != nil {
		return nil, false, err
	}
	// This defer covers early read errors only. The returned frame takes over
	// the very same lease; no payload is copied beyond input -> scratch.
	transferred := false
	defer func() {
		if !transferred {
			lease.Release()
		}
	}()
	target := lease.Get()
	if length > len(target) {
		return nil, false, errTooLong
	}
	if length > len(s.input)-s.cursor {
		return nil, false, errTruncated
	}
	copy(target, s.input[s.cursor:s.cursor+length])
	s.cursor += length
	s.frames++
	transferred = true
	return &Frame{lease, length}, true, nil
}

// inspectSelection ends the rejected or invalid item's scope before Next is
// called again. The accepted I is returned unchanged, not a decoded substitute.
func inspectSelection[I Message](item I, selectRecord func(Record) bool) (keep bool, err error) {
	defer func() {
		if !keep {
			item.Release()
		}
	}()
	record, err := item.Decode()
	if err != nil {
		return false, err
	}
	return selectRecord(record), nil
}

func nextSelected[I Message](source Source[I], selectRecord func(Record) bool) (I, bool, error) {
	var zero I
	for {
		item, ok, err := source.Next()
		if err != nil || !ok {
			return zero, false, err
		}
		keep, err := inspectSelection(item, selectRecord)
		if err != nil {
			return zero, false, err
		}
		if keep {
			return item, true, nil
		}
	}
}
