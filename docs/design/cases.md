# Earlier design cases

Use these counterexamples to challenge the [working candidate](candidate.md).
The earlier spellings below are neither current proposals nor a work queue.

## Work the language must support

Each row changes the problem, not just the number of lines. The right
column is a check on the proposed experience, not a feature request.

| Program | Change to make | Question the design must answer |
| --- | --- | --- |
| [Greeting](everyday.md#greeting) | Redirect output to a broken pipe | Who reports failure? |
| [Calculator](everyday.md#calculator) | Import the operation and pass an overflowing value | Can callers distinguish invalid input from arithmetic failure? |
| [Word count](everyday.md#word-count) | Include non-ASCII spacing and repeated separators | What are the units and what gets allocated? |
| [Report CLI](report.md) | Replace whole input with a refillable stream, then retain a match | Which data must survive a refill? What output survives a late error? |
| [Configuration parser](config.md) | Return a setting from an imported parser, then replace its input | Does a result own its text? Where must a copy happen? |
| [Generic collection](collection.md) | Wrap a map and update a projected entry through a callback | Can the wrapper preserve useful access without exposing its layout? |
| [HTTP service](service.md) | Add a deadline while clients hold all available connections | Who owns the connection and releases capacity on refusal? |
| Key-value store | Pipeline requests, then interrupt a write before acknowledgement | Which changes committed? Is retry safe? |
| Physics simulation | Change layout and parallelize a reduction | Which changes preserve overflow behavior and numerical order? |
| Tensor computation | Keep an intermediate on a device and abandon the consumer | Where are transfers, synchronization and safe storage reuse visible? |
| Embedded controller | Replace dynamic storage with a fixed budget and remove the host runtime | What still works, and how does exhaustion reach the caller? |
