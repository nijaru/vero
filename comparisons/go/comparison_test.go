package main

import (
	"bytes"
	"errors"
	"io"
	"iter"
	"testing"
)

// Unlike a Vero rejection witness, this is legal Go: an escaped read-only view
// survives explicit release and sees the next frame. All backing remains alive.
func TestSelectedItemEscapeAndStaleView(t *testing.T) {
	var backing [4]byte
	pool := newPool(backing[:])
	source := &Framed{input: []byte{2, 0, 3, 2, 1, 10, 2, 1, 20}, pool: pool}
	selectRecord := func(r Record) bool { return r.Kind == 1 }
	first, ok, err := nextSelected[*Frame](source, selectRecord)
	if err != nil || !ok {
		t.Fatalf("selection: ok=%v err=%v", ok, err)
	}
	if source.frames != 2 || pool.returns != 1 {
		t.Fatal("rejected lease was not returned before selection")
	}
	record, err := first.Decode()
	if err != nil || record.Value != 10 {
		t.Fatalf("decode: %+v %v", record, err)
	}
	if &record.Payload.bytes[0] != &backing[0] {
		t.Fatal("selected payload is not borrowing the scratch buffer")
	}
	if _, err := pool.Checkout(); !errors.Is(err, errNoBuffer) {
		t.Fatalf("retained item should occupy pool: %v", err)
	}
	first.Release()
	second, ok, err := nextSelected[*Frame](source, selectRecord)
	if err != nil || !ok {
		t.Fatalf("second selection: ok=%v err=%v", ok, err)
	}
	defer second.Release()
	if record.Payload.At(1) != 20 {
		t.Fatal("stale borrowed payload should observe the reused live backing")
	}
}

func TestIndexRecoverySharesBacking(t *testing.T) {
	input := []byte("a=old\n")
	index, err := parse(input)
	if err != nil {
		t.Fatal(err)
	}
	entry, ok := index.Find("a")
	if !ok {
		t.Fatal("missing a")
	}
	recovered := index.IntoBytes()
	if &recovered[0] != &input[0] || index.Count() != 0 {
		t.Fatal("recovery must transfer storage and clear the index")
	}
	recovered[2] = 'n'
	// This is an intentionally stale alias control, NOT the recover CLI's use.
	if !entry.Value.EqualString("nld") {
		t.Fatal("Go views do not enforce borrow-before-recovery discipline")
	}
}

func matchingRows(index *Index, key []byte) iter.Seq[Entry] {
	return func(yield func(Entry) bool) {
		for i := range index.Count() {
			row := index.Entry(i)
			if bytes.Equal(row.Key.bytes, key) && !yield(row) {
				return
			}
		}
	}
}

func TestLazyRecordsPreview(t *testing.T) {
	index, err := parse([]byte("level=info\nmode=slow\nlevel=warn\nlevel=error\n"))
	if err != nil {
		t.Fatal(err)
	}
	query := []byte("level")
	next, stop := iter.Pull(matchingRows(index, query))
	defer stop()
	first, okFirst := next()
	second, okSecond := next()
	stop()
	frozen, stopFrozen := iter.Pull(matchingRows(index, bytes.Clone(query)))
	defer stopFrozen()
	query[0] = 'L'
	if row, ok := frozen(); !ok || !row.Value.EqualString("info") {
		t.Fatal("an owned query snapshot should survive the caller's edit")
	}
	stopFrozen()
	if !okFirst || !okSecond || !first.Value.EqualString("info") || !second.Value.EqualString("warn") {
		t.Fatal("stopping the preview and reusing the query must not alter the rows")
	}

	// Capture the query slice without a copy; Go allows the caller to change the
	// filter's key between steps. There is no concurrent access here.
	query[0] = 'l'
	next, stopEarly := iter.Pull(matchingRows(index, query))
	defer stopEarly()
	if _, ok := next(); !ok {
		t.Fatal("expected a first match")
	}
	query[0] = 'L'
	if _, ok := next(); ok {
		t.Fatal("the next step should see the rewritten key")
	}
	stopEarly()

	saved := string(first.Value.bytes)
	old := index.IntoBytes()
	old[6] = 'I'
	if saved != "info" || !first.Value.EqualString("Info") {
		t.Fatal("an owned snapshot is stable; the retained view still aliases the input")
	}
}

type writeStep struct {
	count int
	err   error
}
type scriptedWriter struct {
	*Memory
	steps []writeStep
}

func (s *scriptedWriter) WriteSome(input []byte) (int, error) {
	if len(s.steps) == 0 {
		return s.Memory.WriteSome(input)
	}
	step := s.steps[0]
	s.steps = s.steps[1:]
	n, err := s.Memory.WriteSome(input[:step.count])
	if err != nil {
		return n, err
	}
	return n, step.err
}

func TestShortSuccessWritersDoNotImplementIOWriter(t *testing.T) {
	var backing [8]byte
	memory := newMemory(backing[:], -1, 0)
	for _, writer := range []Writer{memory, newBuffered(memory), &PrefixError{memory, true}} {
		if _, ok := any(writer).(io.Writer); ok {
			t.Fatal("short-success protocol must not advertise strict io.Writer semantics")
		}
	}
}

func TestDrainCombinedProgressAndZeroProgress(t *testing.T) {
	for _, test := range []struct {
		name    string
		second  writeStep
		pending []byte
		cause   error
	}{
		{"short_then_error_with_prefix", writeStep{1, errRefused}, []byte{}, errRefused},
		{"short_then_zero_progress", writeStep{0, nil}, []byte{20}, io.ErrNoProgress},
	} {
		t.Run(test.name, func(t *testing.T) {
			var backing [8]byte
			memory := newMemory(backing[:], -1, 0)
			sink := &scriptedWriter{memory, []writeStep{{1, nil}, test.second}}
			output := newBuffered(sink)
			if _, err := writeAll(output, []byte{10, 20}); err != nil {
				t.Fatal(err)
			}
			_, err := output.IntoFlushed()
			var failure *FinishError
			var drain *DrainError
			if !errors.As(err, &failure) || !errors.As(err, &drain) || !errors.Is(err, test.cause) {
				t.Fatalf("expected failed completion with drain cause: %v", err)
			}
			if failure.Output != output || drain.Accepted != 2-len(test.pending) ||
				!bytes.Equal(failure.Output.Pending(), test.pending) {
				t.Fatal("lost failed owner or incorrect retained suffix/progress")
			}
			if _, err := failure.Output.IntoFlushed(); err != nil {
				t.Fatal(err)
			}
			if !bytes.Equal(memory.Output(), []byte{10, 20}) || memory.flushes != 1 {
				t.Fatal("retry duplicated or lost output")
			}
		})
	}
}

func TestDrainFailureDoesNotAcceptNewInput(t *testing.T) {
	var backing [8]byte
	memory := newMemory(backing[:], 1, 0)
	output := newBuffered(memory)
	if _, err := writeAll(output, []byte{10, 20}); err != nil {
		t.Fatal(err)
	}
	n, err := writeAll(output, []byte{30})
	if n != 0 || !errors.Is(err, errRefused) || !bytes.Equal(output.Pending(), []byte{20}) {
		t.Fatalf("old drain must accept none of new input: n=%d err=%v pending=%v", n, err, output.Pending())
	}
	if _, err := writeAll(output, []byte{30}); err != nil {
		t.Fatal(err)
	}
	if _, err := output.IntoFlushed(); err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(memory.Output(), []byte{10, 20, 30}) {
		t.Fatal("retry must not resubmit old accepted prefix")
	}
}

func TestBodyFailureKeepsEmittedPrefixWithoutFlush(t *testing.T) {
	var backing [8]byte
	sink := newMemory(backing[:], -1, 0)
	output := newBuffered(sink)
	bodyError := errors.New("body failed after emission")
	disposed := false
	_, err := withBuffer(output, func(w *Buffered) (int, error) {
		if _, err := writeAll(w, []byte{10, 20, 30}); err != nil {
			t.Fatal(err)
		}
		return 0, bodyError
	}, func(int) { disposed = true })
	var body *BodyError
	if !errors.As(err, &body) || !errors.Is(err, bodyError) {
		t.Fatalf("body error: %v", err)
	}
	if !bytes.Equal(sink.Output(), []byte{10, 20}) || sink.flushes != 0 || output.pending != 0 || disposed {
		t.Fatal("body failure must discard only pending bytes and not dispose a nonexistent success")
	}
}

func TestCompletionSuccessTransfersGuard(t *testing.T) {
	destroyed := 0
	guard := &CompletionGuard{&destroyed, true}
	var backing [8]byte
	sink := newMemory(backing[:], -1, 0)
	completed, err := withBuffer(newBuffered(sink), func(w *Buffered) (*CompletionGuard, error) {
		_, err := writeAll(w, []byte{9})
		return guard, err
	}, (*CompletionGuard).Close)
	if err != nil {
		t.Fatal(err)
	}
	if completed.Value != guard || completed.Sink != sink || destroyed != 0 || sink.flushes != 1 {
		t.Fatal("successful completion must transfer actual value and sink without disposing success")
	}
	completed.Value.Close()
	if destroyed != 1 {
		t.Fatal("caller must explicitly release the transferred success")
	}
}

type refusingOutput struct{}

func (refusingOutput) Write([]byte) (int, error) { return 0, errRefused }

func TestCLIReportsFinalOutputFailure(t *testing.T) {
	var stderr bytes.Buffer
	status := run([]string{"pipeline", "borrowed_refusal"}, bytes.NewReader(nil), refusingOutput{}, &stderr)
	if status != 1 || stderr.String() != "io error\n" {
		t.Fatalf("status=%d stderr=%q", status, stderr.String())
	}
}
