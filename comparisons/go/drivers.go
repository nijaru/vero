package main

import (
	"encoding/json"
	"errors"
	"fmt"
)

// encoding/json treats []byte as base64; the protocol requires byte numbers.
// This conversion is observation-only, never an application payload copy.
type Numbers []byte

func (n Numbers) MarshalJSON() ([]byte, error) {
	values := make([]int, len(n))
	for i, b := range n {
		values[i] = int(b)
	}
	return json.Marshal(values)
}
func snapshot(n Numbers) Numbers { return append(Numbers{}, n...) }

func poolReusable(pool *Pool[[]byte]) bool {
	lease, err := pool.Checkout()
	if err != nil {
		return false
	}
	defer lease.Release()
	return true
}
func setSentinel(pool *Pool[[]byte]) error {
	lease, err := pool.Checkout()
	if err != nil {
		return err
	}
	defer lease.Release()
	lease.Get()[3] = 99
	return nil
}
func checkSentinel(pool *Pool[[]byte]) (bool, error) {
	lease, err := pool.Checkout()
	if err != nil {
		return false, err
	}
	defer lease.Release()
	return lease.Get()[3] == 99, nil
}

func pipelineRecords(name string, input []byte) (map[string]any, error) {
	var backing [4]byte
	pool := newPool(backing[:])
	source := &Framed{input: input, pool: pool}
	minimum, limit := byte(10), 8
	if name == "threshold" {
		minimum = 20
	}
	if name == "refused_item" {
		limit = 1
	}
	processor := &Processor[*Frame]{Source: source, Config: Config{minimum, true}}
	rows := newBounded[Row](limit)
	var bytes [8]byte
	sink := newMemory(bytes[:], -1, 0)
	completed, err := processor.Run(rows, sink)
	switch name {
	case "success", "threshold":
		if err != nil {
			return nil, err
		}
		if err := setSentinel(pool); err != nil {
			return nil, err
		}
		reused, err := checkSentinel(pool)
		if err != nil {
			return nil, err
		}
		pool.Close() // only now inspect caller-owned backing independently
		return map[string]any{
			"accepted": completed.Value.Accepted, "sum": completed.Value.Sum,
			"checksum": completed.Value.Checksum, "audit_calls": processor.Audit.Calls,
			"frames": source.frames, "rows": rows.Items, "output": sink.Output(),
			"flushes": sink.flushes, "reused": reused, "backing": backing[3],
			"checkouts": pool.checkouts, "returns": pool.returns,
		}, nil
	case "refused_item":
		var refusal *Refused[Row]
		if !errors.As(err, &refusal) {
			return nil, fmt.Errorf("expected row refusal, got %v", err)
		}
		return map[string]any{
			"error": refusal.Cause, "refused": refusal.Item, "rows": rows.Items,
			"accepted": processor.Stats.Accepted, "sum": processor.Stats.Sum,
			"audit_calls": processor.Audit.Calls, "output": sink.Output(),
			"pool_reusable": poolReusable(pool),
		}, nil
	default:
		if err == nil {
			return nil, errors.New("expected pipeline error")
		}
		var body *BodyError
		if !errors.As(err, &body) {
			return nil, err
		}
		return map[string]any{
			"error": body.Err.Error(), "cursor": source.cursor, "rows": rows.Items,
			"output": sink.Output(), "pool_reusable": poolReusable(pool),
		}, nil
	}
}

func mutateRefused(pool *Pool[[]byte]) (bool, *byte, error) {
	lease, err := pool.Checkout()
	if err != nil {
		return false, nil, err
	}
	defer lease.Release()
	target := newBounded[*Lease[[]byte]](0)
	refusal := target.Insert(lease)
	if refusal == nil {
		return false, nil, errors.New("expected lease refusal")
	}
	actual := refusal.Item
	actual.Get()[0] = 7
	return actual == lease, &actual.Get()[0], nil
}
func observeRefused(pool *Pool[[]byte], address *byte) (bool, byte, error) {
	again, err := pool.Checkout()
	if err != nil {
		return false, 0, err
	}
	defer again.Release()
	return &again.Get()[0] == address, again.Get()[0], nil
}
func borrowedRefusal() (map[string]any, error) {
	var backing [4]byte
	pool := newPool(backing[:])
	identity, address, err := mutateRefused(pool)
	if err != nil {
		return nil, err
	}
	reused, value, err := observeRefused(pool, address)
	if err != nil {
		return nil, err
	}
	pool.Close()
	return map[string]any{"refused_identity": identity, "reused": reused, "value": value}, nil
}

func retryOutput(name string) (map[string]any, error) {
	var bytes [8]byte
	allowance, failures := -1, 0
	if name == "partial_write_retry" {
		allowance = 1
	}
	if name == "empty_buffer_retries_flush" {
		failures = 1
	}
	memory := newMemory(bytes[:], allowance, failures)
	var sink Writer = memory
	if name == "error_with_prefix_retry" {
		sink = &PrefixError{Writer: memory, armed: true}
	}
	output := newBuffered(sink)
	if _, err := writeAll(output, []byte{10, 20}); err != nil {
		return nil, err
	}
	_, err := output.IntoFlushed()
	var failure *FinishError
	if !errors.As(err, &failure) {
		return nil, fmt.Errorf("expected completion failure, got %v", err)
	}
	accepted := memory.written
	pending := snapshot(failure.Output.Pending())
	if _, err := failure.Output.IntoFlushed(); err != nil {
		return nil, err
	}
	return map[string]any{
		"accepted_before_retry": accepted, "pending_before_retry": pending,
		"output": memory.Output(), "flushes": memory.flushes,
	}, nil
}

type CompletionGuard struct {
	destroyed *int
	live      bool
}

func (g *CompletionGuard) Close() {
	if !g.live {
		panic("double guard cleanup")
	}
	(*g.destroyed)++
	g.live = false
}

func completionFailure() (map[string]any, error) {
	destroyed := 0
	guard := &CompletionGuard{&destroyed, true}
	var bytes [8]byte
	sink := newMemory(bytes[:], -1, 1)
	_, err := withBuffer(newBuffered(sink), func(w *Buffered) (*CompletionGuard, error) {
		_, err := writeAll(w, []byte{9})
		if err != nil {
			guard.Close() // the body still owns it on body failure
			return nil, err
		}
		return guard, nil
	}, (*CompletionGuard).Close)
	var failure *FinishError
	if !errors.As(err, &failure) {
		return nil, fmt.Errorf("expected completion failure, got %v", err)
	}
	return map[string]any{
		"output": sink.Output(), "destroyed": destroyed, "flushes": sink.flushes,
		"pending": failure.Output.Pending(),
	}, nil
}

func runPipeline(name string, input []byte) (map[string]any, error) {
	switch name {
	case "success", "threshold", "refused_item", "parse_error_returns_buffer",
		"too_long_returns_buffer", "truncated_returns_buffer":
		return pipelineRecords(name, input)
	case "borrowed_refusal":
		return borrowedRefusal()
	case "partial_write_retry", "error_with_prefix_retry", "empty_buffer_retries_flush":
		return retryOutput(name)
	case "completion_failure_destroys_success":
		return completionFailure()
	default:
		return nil, fmt.Errorf("unknown pipeline case %q", name)
	}
}
