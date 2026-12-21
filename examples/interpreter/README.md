# An expression interpreter in Vero

Run these commands from `examples/interpreter`:

```sh
printf '2+3*4\n(2+3)*4\n' | vero run
vero run -- -i
```

The first command prints `14` and `20`. At the interactive prompt, try:

```text
> base = 10
10
> make = fn(x) fn(y) base + x * y
<function>
> twice = make(2)
<function>
> base = 100
100
> twice(3)
16
> twice = missing
UnknownName(8)
> twice(3)
16
```

The function keeps the value of `base` from its definition and the value
of `x` from the call to `make`. Rebinding either name later cannot change
those values. A definition publishes its result only after evaluation
succeeds, so the failed replacement leaves `twice` callable.

## Running a file

Save the input lines without prompts in `sample.expr` and run
`vero run -- sample.expr`. File and piped input stop on the first error.
Interactive mode writes prompts and expression errors to stderr and
continues until EOF. All modes print results to stdout and skip blank
lines. Input and output failures stop the session.

Each nonblank line contains an expression or `name = expression`.
Names use ASCII letters, underscores and non-leading digits. A function
takes one or more distinct parameters. Its body ends at the enclosing
comma, closing parenthesis or end of line. Calls bind tighter than
multiplication, then come left-associative addition and subtraction.
Decimal literals are nonnegative; subtraction can produce negative values.

## Calling with several arguments

`distance = fn(x, y) x - y` defines a function you call as
`distance(9, 2)`. Arguments run left to right. The interpreter checks
the argument count at the opening parenthesis after evaluating them.
`distance(9)` reports `WrongArity` with the site, expected count and
actual count. To keep a partial application, return a function explicitly:
`from = fn(x) fn(y) x - y` then `from(9)(2)`.

## Following a captured value

1. The [parser](src/parser/lib.vro) emits operands before their operator.
   Inside a function it assigns a slot to each distinct name used from
   an outer scope. The enclosing code loads those values when it creates
   the function, not on each call.
2. The [evaluator](src/lib.vro) stores shared function bodies and the
   captured values, not the input line or a copy of the entire session.
   A call borrows the captures and the argument slots already on the
   caller's stack. A returned function retains its own captures. A top-level
   expression instead borrows the current line for global lookups.
3. The [driver](src/main/main.vro) counts lines from one. Byte offsets
   start at zero. If a stored function overflows, the file error identifies
   the calling line and the operator's original line and byte.

Long arithmetic chains use an iterative stack. Syntactic nesting and
closure retention depth are limited to 64, as are active evaluation
frames including the top level. Each line gets 100,000 instructions
across all its calls. These limits do not bound total session memory.

Run `vero test` for [examples of shadowing and failure](src/lib_test.vro).
