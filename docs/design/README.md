# Which Vero would you want to change?

The [constitution](../constitution.md) asks for complexity proportional to
the problem. Start with [the working candidate](candidate.md). Read its
three programs and try the [callback edits](reader.md)
before comparing earlier drafts. These are paper languages, not compiler examples.
Use the [guide](../guide/README.md) for runnable Vero.

| Design history | What carries information across a call? |
| --- | --- |
| [A · Small core](a.md) | Plain values, explicit results, scoped library operations |
| [B · Immutable values](b.md) | Persistent values, inferred effects, structured expressions |
| [C · Explicit access](c.md) | Owned storage, temporary access and published dependencies |
| [Design 1](synthesis.md) | Combine the three models and test selections that outlive a call |
| [Remove returned views](without-views.md) | Caller buffers, scoped consumers and reply plans |
| [Design 2](design-2.md) | Borrow parameters by default, name the sources of a returned view |
| [Compare failure models](failure.md) | Distinguish identical errors at different stages |
| [Design 3](design-3.md) | Preserve error origin and existing loans through ordinary result values |
| [Design 4](design-4.md) | Share traversal without forcing plain predicates to invent errors |
| [Design 5](design-5.md) | Distinguish retained cursor storage from a temporary visit |
| [Design 6](design-6.md) | Read the same call, access and failure rules across all three programs |
| [Callback edits](callback-edits.md) | Predict what a wrapper can invoke, mutate, return or retain |
| Design 7 | Check the consolidated programs against one [review grammar](surface.lark) |
| Design 8 | Apply one access rule to receivers and ordinary arguments |
| Design 9 | Keep stage names explicit without repeating the destination enum |
| [Design 10](candidate.md) | Distinguish transferring a view from borrowing its local binding |

Read one candidate at a time: a programmer should be able
to learn one set of rules and use it in all three programs. Then compare
one program across languages. None of these sketches settles the full
language. In particular, sharing, fallible allocation and generic effects
must survive harder edits before any claim about simplicity or cost.

## Same work, same observations

### 1. CLI: retain the longest warning

Read UTF-8 lines from stdin through EOF. Exclude LF only. Count CR as a
byte. Accept a final line without LF. Reject invalid UTF-8 or more than
65,536 bytes in a line, even if the writer leaves the pipe open after the
first excess byte. Apply these checks to nonmatching lines too.
Keep the first longest line beginning with `WARN ` by **byte** length.
Print that entire line and LF, or nothing if there is no match. A late
input error must produce no stdout. Output failure must fail the command,
not retry. Bound retained input independently of file length.

```text
WARN a
INFO something much longer
WARN café
WARN abcde
```

Expected: `WARN café` and LF. The last two warnings tie in bytes. **Edit:**
replace the line source with a decoder that overwrites the same scratch
storage on every call. Can a programmer tell what preserves the winner?

**Validation cases:** feed an exact-limit warning followed by LF and a
short `INFO` record that overwrites the same scratch. The entire original
warning must survive. Separately, append an invalid record to a valid winner:
there must be no output. With stdout closed, a winner must cause output
failure and no match must still succeed.

### 2. Library: select one of two values

Export a generic `better` function. The caller supplies a strict comparison;
compare the right candidate against the left once. Keep the left on ties.
An imported client selects the shorter queue by depth and prints its name.
Both original queues must remain usable. **Edit:** replace the left queue
before printing the selected name. Does the program still mean the same
thing? What if the queue owns a nonduplicable socket?

**Validation cases:** on a tie, select the left queue and then change which
queue is active. Send one byte through the selection and check which peer
receives it. Test overwriting the owner separately from rebinding a pointer.
A failed comparison must not dispatch a byte. Try replacing a queue before
examining the result, then after extracting an independent error.

### 3. Service: echo one path per connection

Serve HTTP/1.1 on loopback for 30 seconds. Return status 200 and the exact
request path bytes, without the query, for a valid GET. A handler returns
before the server writes the response. Assume the parser normally reuses
request storage. The path must still be valid at write time.

Limit accepted connections to two, including those pending dispatch or
closing. No keep-alive, upgrades or request bodies. Reject headers over
8 KiB. Each connection gets five seconds from acceptance through writing,
subject to the earlier server deadline. A bad client or connection failure
ends that connection only. Listener or worker admission failure stops the
server with an error. Normal expiry stops admission and requests cancellation.
In both cases drain and close before returning. There is no guarantee that
cleanup finishes at the deadline or that a successful write was processed.

**Edit:** stall two clients, then expire the server while it waits for
capacity. Separately refuse dispatch after acceptance. Who closes the
socket? Can a third connection slip through before cleanup finishes?

## Reading the sketches

The consolidated candidate uses a file per block. Earlier explorations and
edit exercises also include fragments. `std` names
are proposed library primitives, not existing dependencies. Their contracts
above hold even when the spelling differs. Assume checked arithmetic, UTF-8
text, lexical cleanup on ordinary exits and nonzero CLI exit on unhandled
failure. An application may report failure on stderr. No candidate gets
credit for omitted work: distinguish source obligations, library obligations
and costs that still need measurement.

The [earlier cases](cases.md) are a bank of edits, not a queue. Bring one
back when it separates alternatives. The [roadmap](../roadmap.md#current-priorities)
tracks the active design question.
