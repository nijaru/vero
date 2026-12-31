# 5. Modules and projects

Move the sum into a module that both the executable and its tests can
use. Start in a directory outside any existing package.

```sh
vero init meter
cd meter
mkdir src/stats
```

`vero.toml` identifies the package. Each directory under the source root,
including `src` itself, is one module. Ordinary `.vro` files in the same
directory share declarations and privacy. No file list is needed.

## Give the package a small public API

Create `src/stats/lib.vro`. The file name is a convention. The directory
name makes this the `stats` module.

```vero
# src/stats/lib.vro
pub fn total(samples: [int]) -> int ! NumericError {
    var sum = 0
    for n in samples {
        sum = sum.try_add(n)?
    }
    return sum
}
```

Replace `src/main.vro`. One leading dot starts at the current module.
`pub import` re-exports `total` from the package root. This gives callers
a stable name even if you later move the implementation.

```vero
# src/main.vro
pub import .stats.total

fn main() {
    import std.fmt
    let samples = [10, 12, 20]
    let sum = total(samples) catch _ => {
        print("overflow")?
        return
    }
    print(sum, fmt.radix(sum, 16))?
}
```

`fmt` is visible from the import to the end of the block. An ordinary
top-level import is file-local. The public import, by contrast, is
available to other files in the root module, including its tests.

Replace `src/main_test.vro`. Files ending in `_test.vro` participate in
package tests, not ordinary builds. Exercise the failure path as well as
the sample input.

```vero
# src/main_test.vro
test "total readings" {
    let samples = [10, 12, 20]
    assert(total(samples) == Ok(42))
}

test "reject overflow" {
    let samples = [int.max, 1]
    assert(total(samples).is_err())
}
```

## Check the interface and run the package

```sh
vero fmt
vero fmt --check
vero check src/stats
vero check --all
vero test --list
vero test
vero inspect --public src
vero run
```

`vero fmt` rewrites files; `--check` only reports differences. Checking
`src/stats` follows its imports. `--all` also finds modules the executable
doesn't import. `test --list` discovers the two tests without checking
their bodies or running them. `vero test` does both. `inspect --public src`
shows what the root exports as readable text; `inspect --api src` emits
that interface as versioned JSON for tools. The last command prints the
total in decimal and hexadecimal:

```text
42 2a
```

## Change a public signature

Before editing, open `src/stats/lib.vro` and ask your editor for incoming
calls to `total`. You should see `main` and both tests without opening
their files. Find References also includes the re-export.

Save the checked interface of the module you're changing:

```sh
vero inspect --api src/stats > before.json
```

Run `vero check --timings` twice without editing. Look for
`check_cache_hit=true` on the warm run. Now let callers supply a starting
balance. In `src/stats/lib.vro`, change the parameter list to
`(samples: [int], initial: int)` and start with `var sum = initial`.

Compare the same module in the same checkout. The package identity
includes its path, so moving the checkout adds noise.

```sh
vero inspect --api src/stats > after.json && diff -u before.json after.json
```

Look for the new parameter and the changed signature. The diff can also
show facts such as `may_suspend` that change without a signature edit.
An unchanged interface doesn't guarantee unchanged behavior.

Run `vero check --message-format json`. On stderr, `V1010` reports
`missing required argument initial`. Follow `primary` to the call in
`src/main.vro` and `related` to the new parameter in `src/stats/lib.vro`.

Change `total(samples)` to `total(samples, 0)` in both `src/main.vro` and
`src/main_test.vro`. Ordinary checks skip test files, so run both commands:

```sh
vero check --timings
vero test
```

Compare the edited check's `check_cache_hit=false` and `wall` time with
the warm run. Both tests should still pass. To exercise the new argument,
change the first assertion to `assert(total(samples, 8) == Ok(50))` and
rerun `vero test`.

For editor diagnostics, configure your language client to start `vero lsp`
over standard input and output. See [editor setup](../../editors/README.md)
and [Ledger](../../examples/ledger/README.md) for a larger package.

Next: [Fast code and concurrency](06-fast-code-and-concurrency.md).
