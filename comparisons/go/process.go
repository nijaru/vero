package main

// Row's payload is the deliberate ownership copy at the storage boundary.
type Row struct {
	Value   byte    `json:"value"`
	Payload Numbers `json:"payload"`
}

func own(record Record) Row {
	payload := make(Numbers, record.Payload.Len())
	for i := range payload {
		payload[i] = record.Payload.At(i)
	}
	return Row{record.Value, payload}
}

type Refused[T any] struct {
	Item  T
	Cause string
}

func (r *Refused[T]) Error() string { return r.Cause }

type Store[T any] interface {
	Insert(T) *Refused[T]
}

type Bounded[T any] struct {
	Items []T
	limit int
}

func newBounded[T any](limit int) *Bounded[T] {
	return &Bounded[T]{Items: make([]T, 0), limit: limit}
}
func (s *Bounded[T]) Insert(item T) *Refused[T] {
	if len(s.Items) >= s.limit {
		return &Refused[T]{Item: item, Cause: "Policy"}
	}
	// Native Go allocation failure is not a recoverable per-insert error.
	s.Items = append(s.Items, item)
	return nil
}

type Stats struct{ Accepted, Sum int }
type Config struct {
	Minimum byte
	Enabled bool
}
type Phase uint8

const (
	Before Phase = iota
	Accepted
)

type Audit struct{ Calls int }

// Account is a nominal, named callback; its method value captures the Audit
// pointer. No signature adapter or clone of the accounting state is needed.
func (a *Audit) Account(stats *Stats, config *Config, phase Phase, value byte) {
	a.Calls++
	if phase == Accepted && config.Enabled {
		stats.Accepted++
		stats.Sum += int(value)
	}
}

type Report struct{ Accepted, Sum, Checksum int }

func checksum(payload View) int {
	sum := 0
	for i := 0; i < payload.Len(); i++ {
		sum += int(payload.At(i))
	}
	return sum
}

// A per-item helper keeps the defer inside the loop's resource scope.
func processItem[I Message](item I, stats *Stats, config *Config,
	account func(*Stats, *Config, Phase, byte), target Store[Row], output *Buffered,
) (int, error) {
	defer item.Release()
	record, err := item.Decode()
	if err != nil {
		return 0, err
	}
	account(stats, config, Before, record.Value)

	if refusal := target.Insert(own(record)); refusal != nil {
		return 0, refusal
	}

	one := [1]byte{record.Value}
	if _, err := writeAll(output, one[:]); err != nil {
		return 0, err
	}
	account(stats, config, Accepted, record.Value)

	return checksum(record.Payload), nil
}

func process[I Message](source Source[I], stats *Stats, config *Config,
	account func(*Stats, *Config, Phase, byte), selectRecord func(Record) bool,
	target Store[Row], output *Buffered,
) (Report, error) {
	total := 0
	for {
		item, ok, err := nextSelected(source, selectRecord)
		if err != nil {
			return Report{}, err
		}
		if !ok {
			return Report{stats.Accepted, stats.Sum, total}, nil
		}
		sum, err := processItem(item, stats, config, account, target, output)
		if err != nil {
			return Report{}, err
		}
		total += sum
	}
}

// This generic forwarding boundary exercises the same Source/Message and Store
// contracts as process, independently of concrete Framed/Lease implementations.
func forwardProcess[I Message](source Source[I], stats *Stats, config *Config,
	account func(*Stats, *Config, Phase, byte), selectRecord func(Record) bool,
	target Store[Row], output *Buffered,
) (Report, error) {
	return process(source, stats, config, account, selectRecord, target, output)
}

type Processor[I Message] struct {
	Source Source[I]
	Stats  Stats
	Audit  Audit
	Config Config
}

func (p *Processor[I]) Run(target Store[Row], sink Writer) (Completed[Report], error) {
	minimum := p.Config.Minimum
	selectRecord := func(r Record) bool { return r.Kind == 1 && r.Value >= minimum }
	return withBuffer(newBuffered(sink), func(output *Buffered) (Report, error) {
		return forwardProcess(p.Source, &p.Stats, &p.Config, p.Audit.Account,
			selectRecord, target, output)
	}, nil)
}
