# Find jobs by title or team

```sh
cargo run --locked -- run examples/job-queue/app -- examples/job-queue/jobs.txt title build
# 2 web build
cargo run --locked -- run examples/job-queue/app -- examples/job-queue/jobs.txt team ops
# 1 ops lint
cargo run --locked -- run examples/job-queue/app -- examples/job-queue/jobs.txt team ops --all
# 1 ops lint
# 3 ops build
```

Each input line has a nonempty team, one separating ASCII space, and a
nonempty title. The title may contain spaces. Input must be valid UTF-8; the
last LF is optional. Sorting is stable, so lookup returns the earliest input
job among equal keys, or prints every match in input order with `--all`.
Ordering and equality are exact byte comparisons, not
locale collation or normalization. The CLI accepts at most 256 jobs and reads
at most 64 KiB. Invalid usage or catalog input exits 2, no match exits 3, and
I/O failure exits 1.

## Keep the sort and search on the same key

[The loader](catalog/lib.vro) creates independently owned rows and releases the file buffer before sorting. Each job owns one line, not separate copies of its team and title. The [ordering module](order/lib.vro) takes a projection such as `Job.title`:

```vero
let ordered = order.sort_view(jobs.view_mut(), catalog.Job.title)
let job = ordered.find(query)
```

The projection has type `fnptr(ref Job) -> ByteView`: each result can borrow the job passed to that invocation. Sorting only borrows keys for each comparison, then swaps the jobs themselves. It doesn't copy or allocate keys. The returned shared view retains the selected projection, so lookup can't accidentally search a title-sorted slice by team. The projection must give consistent keys while the view is used; a function pointer does not promise purity. The stable insertion sort is for this bounded queue, not a recommendation for large inputs.

## Keep all matches without keeping the query

`ordered.matches(query)` finds the two ends of the equal-key run and returns a
shared slice of those jobs. It returns an empty slice for a miss. The search
uses logarithmically many key comparisons, no key or job copies, and no heap
allocation. Iterating the result does not repeat the comparisons. `find` still
uses just the first boundary when only one job is needed.

The [project test](tests/main.vro) overwrites the same query buffer to look up
another title, then uses both results after the query and sorted view have
ended. The ranges still borrow the job storage: resorting while either result
is live rejects. Once both loans end, the same list can be sorted by team.

```sh
cargo run --locked -- test --project examples/job-queue/vero.toml
```

See [generic checking](../../docs/spec/05-generics-and-traits.md#check-once-generics-inference-and-defaults)
for the Clean-Slate contract and [V1 conformance](../../docs/conformance.md)
for the prototype’s supported routes.
