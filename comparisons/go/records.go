package main

import (
	"bytes"
	"fmt"
	"io"
	"os"
)

const inputLimit = 1 << 20

// View exposes observation, not mutation. It does not enforce a lifetime: callers
// must stop using it before releasing/recovering its storage owner.
type View struct{ bytes []byte }

func (v View) Len() int      { return len(v.bytes) }
func (v View) At(i int) byte { return v.bytes[i] }
func (v View) WriteTo(w io.Writer) (int64, error) {
	return io.Copy(w, bytes.NewReader(v.bytes))
}
func (v View) EqualString(s string) bool {
	if len(v.bytes) != len(s) {
		return false
	}
	for i, b := range v.bytes {
		if b != s[i] {
			return false
		}
	}
	return true
}

type span struct{ start, equals, end int }
type Entry struct{ Key, Value View }

// Index retains exactly the input owner plus integer offsets, not record copies.
type Index struct {
	input []byte
	rows  []span
}

type ParseError struct {
	Reason string
	Offset int
}

func (e *ParseError) Error() string { return fmt.Sprintf("%s at %d", e.Reason, e.Offset) }

func keyByte(b byte) bool {
	return b >= 'a' && b <= 'z' || b >= 'A' && b <= 'Z' || b >= '0' && b <= '9' || b == '_'
}

func parse(input []byte) (*Index, error) {
	index := &Index{input: input}
	start, equals := 0, -1
	for i, b := range input {
		if b == '\n' {
			if equals < 0 {
				return nil, &ParseError{"missing equals", start}
			}
			index.rows = append(index.rows, span{start, equals, i})
			start, equals = i+1, -1
		} else if equals < 0 {
			if b == '=' && i > start {
				equals = i
			} else if !keyByte(b) {
				return nil, &ParseError{"invalid byte", i}
			}
		} else if b < 32 || b > 126 {
			return nil, &ParseError{"invalid byte", i}
		}
	}
	if start != len(input) {
		return nil, &ParseError{"missing newline", len(input)}
	}
	return index, nil
}

func (x *Index) Count() int { return len(x.rows) }
func (x *Index) Entry(i int) Entry {
	s := x.rows[i]
	return Entry{View{x.input[s.start:s.equals]}, View{x.input[s.equals+1 : s.end]}}
}
func (x *Index) Find(key string) (Entry, bool) {
	for i := range x.rows {
		e := x.Entry(i)
		if e.Key.EqualString(key) {
			return e, true
		}
	}
	return Entry{}, false
}
func (x *Index) IntoBytes() []byte {
	input := x.input
	x.input, x.rows = nil, nil
	return input
}

func readRecords(path string) ([]byte, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	input, err := io.ReadAll(io.LimitReader(f, inputLimit+1))
	if err != nil {
		return nil, err
	}
	if len(input) > inputLimit {
		return nil, errTooLarge
	}
	return input, nil
}
