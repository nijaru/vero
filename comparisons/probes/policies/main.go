// Stored-policy comparison; standalone Go, standard library only.
package main

import (
	"errors"
	"fmt"
	"math"
	"slices"
)

type Predicate func(uint64) bool
type Summary struct {
	Count int
	Sum   uint64
}
type Cause uint8

const (
	CountOverflow Cause = iota
	SumOverflow
)

type Failure struct {
	Row   int
	Cause Cause
}

func (e *Failure) Error() string { return fmt.Sprintf("row %d: cause %d", e.Row, e.Cause) }

// Partial data and error are separate return values; do not discard the data
// merely because err != nil. This is ordinary Go, not a hidden exception channel.
func summarize(values []uint64, keep Predicate) (Summary, error) {
	partial := Summary{}
	for index, value := range values {
		if !keep(value) {
			continue
		}
		if partial.Count == int(^uint(0)>>1) {
			return partial, &Failure{index + 1, CountOverflow}
		}
		count := partial.Count + 1
		if value > math.MaxUint64-partial.Sum {
			return partial, &Failure{index + 1, SumOverflow}
		}
		partial = Summary{count, partial.Sum + value}
	}
	return partial, nil
}
func through(values []uint64, keep Predicate) (Summary, error) { return summarize(values, keep) }

type Reports struct{ Keep Predicate }

func (r *Reports) Report(values []uint64) (Summary, error) { return through(values, r.Keep) }

type Kind uint8

const (
	Minimum Kind = iota
	Budget
)

type Step struct {
	Kind     Kind
	Argument uint64
}

func closed(configured []Step) Predicate {
	steps := slices.Clone(configured)
	return func(value uint64) bool {
		for index := range steps {
			step := &steps[index]
			switch step.Kind {
			case Minimum:
				if value < step.Argument {
					return false
				}
			case Budget:
				if step.Argument == 0 {
					return false
				}
				step.Argument--
			default:
				panic("invalid closed-plan step")
			}
		}
		return true
	}
}
func open(configured []Predicate) Predicate {
	entries := slices.Clone(configured) // Copying entries does NOT copy their environments.
	return func(value uint64) bool {
		for _, entry := range entries {
			if !entry(value) {
				return false
			}
		}
		return true
	}
}
func minimum(threshold uint64) Predicate {
	return func(value uint64) bool { return value >= threshold }
}
func budget(remaining uint64) Predicate {
	return func(_ uint64) bool {
		if remaining == 0 {
			return false
		}
		remaining--
		return true
	}
}

var errStride = errors.New("stride must be positive")
var errProvider = errors.New("unknown provider")

func everyNth(stride uint64) (Predicate, error) {
	if stride == 0 {
		return nil, errStride
	}
	var cursor uint64
	return func(_ uint64) bool {
		cursor++
		if cursor == stride {
			cursor = 0
			return true
		}
		return false
	}, nil
}

// Different private state, without changing open or Reports. Explicit snapshot
// of the input slice; GC reachability is not affine ownership or resource close.
func membership(values []uint64, remaining uint64) Predicate {
	allowed := slices.Clone(values)
	return func(value uint64) bool {
		if remaining == 0 {
			return false
		}
		remaining--
		return slices.Contains(allowed, value)
	}
}

// A stronger resource control uses an explicit owner protocol, not GC finalizers.
// defer can scope Close; aliases remain possible and use-after-close is dynamic.
type managedEntry struct {
	accept Predicate
	close  func()
}
type managedPlan struct {
	entries []managedEntry
	closed  bool
}

func (p *managedPlan) Accept(value uint64) bool {
	if p.closed {
		panic("closed policy plan")
	}
	for _, entry := range p.entries {
		if !entry.accept(value) {
			return false
		}
	}
	return true
}
func (p *managedPlan) Close() {
	if p.closed {
		return
	}
	p.closed = true
	for _, entry := range p.entries {
		if entry.close != nil {
			entry.close()
		}
	}
	p.entries = nil
}
func managedMembership(values []uint64, remaining uint64, drops *int) managedEntry {
	allowed := slices.Clone(values)
	closed := false
	return managedEntry{
		accept: func(value uint64) bool {
			if closed {
				panic("closed membership")
			}
			if remaining == 0 {
				return false
			}
			remaining--
			return slices.Contains(allowed, value)
		},
		close: func() {
			if closed {
				return
			}
			closed = true
			allowed = nil
			(*drops)++
		},
	}
}

type Spec struct {
	Name     string
	Argument uint64
}
type Maker func(uint64) (Predicate, error)

func build(config []Spec) ([]Predicate, error) {
	providers := map[string]Maker{
		"minimum": func(n uint64) (Predicate, error) { return minimum(n), nil },
		"budget":  func(n uint64) (Predicate, error) { return budget(n), nil },
		"nth":     everyNth,
	}
	entries := make([]Predicate, 0, len(config))
	for _, spec := range config {
		makeEntry, ok := providers[spec.Name]
		if !ok {
			return nil, errProvider
		}
		entry, err := makeEntry(spec.Argument)
		if err != nil {
			return nil, err
		}
		entries = append(entries, entry)
	}
	return entries, nil
}
func mustBuild(config []Spec) []Predicate {
	entries, err := build(config)
	if err != nil {
		panic(err)
	}
	return entries
}
func check(keep Predicate, expected [3]Summary) {
	reports := Reports{keep}
	batches := [][]uint64{{10, 25}, {30, 40}, {50}}
	for index, batch := range batches {
		result, err := reports.Report(batch)
		if err != nil || result != expected[index] {
			panic(fmt.Sprintf("batch %d: %v, %v", index, result, err))
		}
	}
}
func main() {
	check(closed([]Step{{Minimum, 20}, {Budget, 2}}), [3]Summary{{1, 25}, {1, 30}, {0, 0}})
	check(closed([]Step{{Budget, 2}, {Minimum, 20}}), [3]Summary{{1, 25}, {0, 0}, {0, 0}})
	check(closed([]Step{{Budget, 2}, {Budget, 2}}), [3]Summary{{2, 35}, {0, 0}, {0, 0}})
	check(closed(nil), [3]Summary{{2, 35}, {2, 70}, {1, 50}})
	check(open(mustBuild([]Spec{{"minimum", 20}, {"nth", 2}, {"budget", 2}})), [3]Summary{{0, 0}, {1, 30}, {1, 50}})
	check(open(mustBuild([]Spec{{"nth", 2}, {"minimum", 20}, {"budget", 2}})), [3]Summary{{1, 25}, {1, 40}, {0, 0}})
	check(open(mustBuild([]Spec{{"nth", 2}, {"nth", 2}})), [3]Summary{{0, 0}, {1, 40}, {0, 0}})
	check(open(mustBuild([]Spec{{"budget", 2}, {"budget", 2}})), [3]Summary{{2, 35}, {0, 0}, {0, 0}})
	check(open([]Predicate{minimum(20), membership([]uint64{25, 40}, 2)}), [3]Summary{{1, 25}, {0, 0}, {0, 0}})
	for _, threshold := range []uint64{20, 100} {
		drops := 0
		func() {
			plan := managedPlan{entries: []managedEntry{
				{accept: minimum(threshold)}, managedMembership([]uint64{25, 40}, 2, &drops),
			}}
			defer plan.Close()
			expected := [3]Summary{{1, 25}, {0, 0}, {0, 0}}
			if threshold == 100 {
				expected = [3]Summary{}
			}
			check(plan.Accept, expected)
		}()
		if drops != 1 {
			panic("normal/skipped resource cleanup changed")
		}
	}
	// Deliberate alias control: two copies of ONE closure share its budget.
	shared := budget(2)
	check(open([]Predicate{shared, shared}), [3]Summary{{1, 10}, {0, 0}, {0, 0}})
	if _, err := build([]Spec{{"nth", 0}}); !errors.Is(err, errStride) {
		panic("zero stride admitted")
	}
	if _, err := build([]Spec{{"missing", 1}}); !errors.Is(err, errProvider) {
		panic("unknown provider admitted")
	}
	calls := 0
	partial, err := through([]uint64{math.MaxUint64, 1}, func(_ uint64) bool { calls++; return true })
	var failure *Failure
	if partial != (Summary{1, math.MaxUint64}) || !errors.As(err, &failure) || failure.Row != 2 || failure.Cause != SumOverflow || calls != 2 {
		panic("partial progress changed")
	}
	primary := Reports{Keep: closed([]Step{{Minimum, 1}, {Budget, 2}})}
	audit := Reports{Keep: closed([]Step{{Budget, 2}, {Minimum, 2}})}
	if got, err := audit.Report([]uint64{1}); err != nil || got != (Summary{}) {
		panic("audit must reject after spending one slot")
	}
	if got, err := primary.Report([]uint64{math.MaxUint64, 1, 9}); got != partial ||
		!errors.As(err, &failure) || failure.Row != 2 || failure.Cause != SumOverflow {
		panic("primary must retain the atomic prefix on refusal")
	}
	if got, err := primary.Report([]uint64{7}); err != nil || got != (Summary{}) {
		panic("overflow must not refund the primary slot")
	}
	if got, err := audit.Report([]uint64{7}); err != nil || got != (Summary{1, 7}) {
		panic("primary must not mutate the independent audit plan")
	}
	fmt.Println("PASS: closed/open plans, independent/aliased state, private data, scoped close, partial error")
}
