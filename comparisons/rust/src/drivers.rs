use std::fmt::Debug;

use rust_comparison::processing::{Config, Error, Processor};
use rust_comparison::source::{Framed, Pool};
use rust_comparison::store::{Bounded, Cause, Row, Store};
use rust_comparison::writer::{
    self, Buffered, Completed, FlushError, Memory, MemoryState, OutputError, PrefixError, Writer,
};

fn checked<T, E: Debug>(result: Result<T, E>) -> Result<T, String> {
    result.map_err(|error| format!("unexpected error: {error:?}"))
}

fn row_json(row: &Row) -> String {
    format!("{{\"value\":{},\"payload\":{:?}}}", row.value, row.payload)
}

fn rows_json(rows: &[Row]) -> String {
    format!(
        "[{}]",
        rows.iter().map(row_json).collect::<Vec<_>>().join(",")
    )
}

fn success(input: &[u8], minimum: u8) -> Result<String, String> {
    let mut backing = [0; 4];
    let mut rows = Bounded::new(8);
    let mut state = MemoryState::default();
    let (report, audit_calls, frames, reused, checkouts, returns) = {
        let mut pool = Pool::new(backing.as_mut_slice());
        let (report, audit_calls, frames) = {
            let mut processor = Processor::new(
                Framed::new(input, &mut pool),
                Config {
                    minimum,
                    enabled: true,
                },
            );
            let Completed { value, sink: _ } =
                checked(processor.run(&mut rows, Memory::new(&mut state, None, 0)))?;
            (value, processor.audit_calls(), processor.source().frames())
        };
        {
            let mut first = pool.checkout().ok_or("sentinel checkout failed")?;
            first.get_mut()[3] = 99;
        }
        let reused = {
            let second = pool.checkout().ok_or("second sentinel checkout failed")?;
            second.get()[3] == 99
        };
        let (checkouts, returns) = pool.counts();
        (report, audit_calls, frames, reused, checkouts, returns)
    };
    // Pool and all retained descriptors are gone before reading the backing array.
    Ok(format!(
        concat!(
            "{{\"accepted\":{},\"sum\":{},\"checksum\":{},",
            "\"audit_calls\":{},\"frames\":{},\"rows\":{},\"output\":{:?},",
            "\"flushes\":{},\"reused\":{},\"backing\":{},\"checkouts\":{},\"returns\":{}}}"
        ),
        report.accepted,
        report.sum,
        report.checksum,
        audit_calls,
        frames,
        rows_json(rows.items()),
        state.output(),
        state.flushes(),
        reused,
        backing[3],
        checkouts,
        returns
    ))
}

fn refused_item(input: &[u8]) -> Result<String, String> {
    let mut backing = [0; 4];
    let mut pool = Pool::new(backing.as_mut_slice());
    let mut rows = Bounded::new(1);
    let mut state = MemoryState::default();
    let (refused, accepted, sum, audit_calls) = {
        let mut processor = Processor::new(
            Framed::new(input, &mut pool),
            Config {
                minimum: 10,
                enabled: true,
            },
        );
        let refused = match processor.run(&mut rows, Memory::new(&mut state, None, 0)) {
            Err(OutputError::Body(Error::Refused(refused))) => refused,
            other => return Err(format!("expected row refusal, got {other:?}")),
        };
        (
            refused,
            processor.stats().accepted,
            processor.stats().sum,
            processor.audit_calls(),
        )
    };
    let error = match refused.cause {
        Cause::Policy => "Policy",
        Cause::Allocation(error) => return Err(format!("native allocation refusal: {error}")),
    };
    let pool_reusable = pool.checkout().is_some();
    Ok(format!(
        concat!(
            "{{\"error\":\"{}\",\"refused\":{},\"rows\":{},",
            "\"accepted\":{},\"sum\":{},\"audit_calls\":{},\"output\":{:?},\"pool_reusable\":{}}}"
        ),
        error,
        row_json(&refused.item),
        rows_json(rows.items()),
        accepted,
        sum,
        audit_calls,
        state.output(),
        pool_reusable
    ))
}

fn borrowed_refusal() -> Result<String, String> {
    let mut backing = [0; 4];
    let mut pool = Pool::new(backing.as_mut_slice());
    let refused_identity;
    let value;
    {
        let lease = pool.checkout().ok_or("checkout failed")?;
        let address = lease.get().as_ptr();
        let mut target = Bounded::new(0);
        let mut lease = match target.insert(lease) {
            Err(refused) => {
                if !matches!(refused.cause, Cause::Policy) {
                    return Err("expected policy refusal".into());
                }
                refused.item
            }
            Ok(()) => return Err("expected borrowed refusal".into()),
        };
        refused_identity = address == lease.get().as_ptr();
        lease.get_mut()[0] = 7;
        value = lease.get()[0];
    }
    let reused = {
        let again = pool.checkout().ok_or("checkout after refusal failed")?;
        again.get()[0] == value
    };
    Ok(format!(
        "{{\"refused_identity\":{refused_identity},\"reused\":{reused},\"value\":{value}}}"
    ))
}

fn source_error(input: &[u8]) -> Result<String, String> {
    let mut backing = [0; 4];
    let mut pool = Pool::new(backing.as_mut_slice());
    let mut rows = Bounded::new(8);
    let mut state = MemoryState::default();
    let (error, cursor) = {
        let mut processor = Processor::new(
            Framed::new(input, &mut pool),
            Config {
                minimum: 0,
                enabled: true,
            },
        );
        let error = match processor.run(&mut rows, Memory::new(&mut state, None, 0)) {
            Err(OutputError::Body(Error::Read(error))) => format!("{error:?}"),
            Err(OutputError::Body(Error::Parse(error))) => format!("{error:?}"),
            other => return Err(format!("expected source/parse error, got {other:?}")),
        };
        (error, processor.source().cursor())
    };
    let pool_reusable = pool.checkout().is_some();
    Ok(format!(
        "{{\"error\":\"{error}\",\"cursor\":{cursor},\"rows\":{},\"output\":{:?},\"pool_reusable\":{pool_reusable}}}",
        rows_json(rows.items()),
        state.output()
    ))
}

fn retry<W: Writer>(sink: W, inspect: impl Fn(&W) -> (Vec<u8>, usize)) -> Result<String, String> {
    let mut buffer = Buffered::new(sink);
    checked(writer::write_all(&mut buffer, &[10, 20]))?;
    let failure = match buffer.into_flushed() {
        Err(failure) => failure,
        Ok(_) => return Err("expected completion failure".into()),
    };
    let (before, _) = inspect(failure.output.sink());
    // These copies are observation snapshots, not processing payloads.
    let pending = failure.output.pending().to_vec();
    let accepted = match &failure.error {
        FlushError::Drain(error) => error.accepted,
        FlushError::Downstream => before.len(),
    };
    let sink = failure
        .output
        .into_flushed()
        .map_err(|failure| format!("retry failed: {:?}", failure.error))?;
    let (output, flushes) = inspect(&sink);
    Ok(format!(
        "{{\"accepted_before_retry\":{},\"pending_before_retry\":{pending:?},\"output\":{output:?},\"flushes\":{flushes}}}",
        accepted
    ))
}

struct CompletionGuard<'a>(&'a mut usize);
impl Drop for CompletionGuard<'_> {
    fn drop(&mut self) {
        *self.0 += 1;
    }
}

fn completion_failure() -> Result<String, String> {
    let mut destroyed = 0;
    let mut state = MemoryState::default();
    let (output, flushes, pending) = {
        let guard = CompletionGuard(&mut destroyed);
        let sink = Memory::new(&mut state, None, 1);
        let result = writer::with_buffer(Buffered::new(sink), move |writer| {
            writer::write_all(writer, &[9])?;
            Ok::<_, writer::WriteError>(guard)
        });
        let failure = match result {
            Err(OutputError::Completion(failure)) => failure,
            _ => return Err("expected completion failure".into()),
        };
        if failure.error != FlushError::Downstream {
            return Err(format!("unexpected failure: {:?}", failure.error));
        }
        let state = failure.output.sink().state();
        (
            state.output().to_vec(),
            state.flushes(),
            failure.output.pending().to_vec(),
        )
    };
    Ok(format!(
        "{{\"output\":{output:?},\"destroyed\":{destroyed},\"flushes\":{flushes},\"pending\":{pending:?}}}"
    ))
}

pub fn run(case: &str, input: &[u8]) -> Result<String, String> {
    match case {
        "success" => success(input, 10),
        "threshold" => success(input, 20),
        "refused_item" => refused_item(input),
        "borrowed_refusal" => borrowed_refusal(),
        "parse_error_returns_buffer" | "too_long_returns_buffer" | "truncated_returns_buffer" => {
            source_error(input)
        }
        "partial_write_retry" | "empty_buffer_retries_flush" => {
            let mut state = MemoryState::default();
            let (allowance, failures) = if case == "partial_write_retry" {
                (Some(1), 0)
            } else {
                (None, 1)
            };
            retry(Memory::new(&mut state, allowance, failures), |sink| {
                (sink.state().output().to_vec(), sink.state().flushes())
            })
        }
        "error_with_prefix_retry" => {
            let mut state = MemoryState::default();
            retry(PrefixError::new(Memory::new(&mut state, None, 0)), |sink| {
                (
                    sink.sink().state().output().to_vec(),
                    sink.sink().state().flushes(),
                )
            })
        }
        "completion_failure_destroys_success" => completion_failure(),
        _ => Err("unknown pipeline case".into()),
    }
}
