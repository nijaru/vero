#[derive(Debug, PartialEq, Eq)]
pub enum WriteKind {
    Refused,
    NoSpace,
    NoProgress,
}

#[derive(Debug, PartialEq, Eq)]
pub struct WriteError {
    pub accepted: usize,
    pub kind: WriteKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FlushError {
    Drain(WriteError),
    Downstream,
}

/// Accepts an input prefix in order, including any prefix carried by an error.
/// Counts must fit this call's input, not any previous input. Acceptance can mean
/// owned buffering; it does not certify flush. write_all checks count bounds.
pub trait Writer {
    fn write(&mut self, input: &[u8]) -> Result<usize, WriteError>;
    fn flush(&mut self) -> Result<(), FlushError>;
}

pub fn write_all<W: Writer>(writer: &mut W, input: &[u8]) -> Result<(), WriteError> {
    let mut done = 0;
    while done < input.len() {
        match writer.write(&input[done..]) {
            Ok(count) => {
                assert!(count <= input.len() - done, "Writer exceeded its input");
                if count == 0 {
                    return Err(WriteError {
                        accepted: done,
                        kind: WriteKind::NoProgress,
                    });
                }
                done += count;
            }
            Err(error) => {
                assert!(
                    error.accepted <= input.len() - done,
                    "Writer exceeded its input"
                );
                return Err(WriteError {
                    accepted: done + error.accepted,
                    kind: error.kind,
                });
            }
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct MemoryState {
    bytes: [u8; 8],
    written: usize,
    flushes: usize,
}

impl MemoryState {
    pub fn output(&self) -> &[u8] {
        &self.bytes[..self.written]
    }
    pub fn flushes(&self) -> usize {
        self.flushes
    }
}

#[derive(Debug)]
pub struct Memory<'a> {
    state: &'a mut MemoryState,
    allowance: Option<usize>,
    flush_failures: usize,
}

impl<'a> Memory<'a> {
    pub fn new(
        state: &'a mut MemoryState,
        allowance: Option<usize>,
        flush_failures: usize,
    ) -> Self {
        Self {
            state,
            allowance,
            flush_failures,
        }
    }
    pub fn state(&self) -> &MemoryState {
        self.state
    }
}

impl Writer for Memory<'_> {
    fn write(&mut self, input: &[u8]) -> Result<usize, WriteError> {
        if input.is_empty() {
            return Ok(0);
        }
        if self.allowance == Some(0) {
            self.allowance = None;
            return Err(WriteError {
                accepted: 0,
                kind: WriteKind::Refused,
            });
        }
        let count = input
            .len()
            .min(self.allowance.unwrap_or(input.len()))
            .min(self.state.bytes.len() - self.state.written);
        if count == 0 {
            return Err(WriteError {
                accepted: 0,
                kind: WriteKind::NoSpace,
            });
        }
        let end = self.state.written + count;
        self.state.bytes[self.state.written..end].copy_from_slice(&input[..count]);
        self.state.written = end;
        if let Some(remaining) = &mut self.allowance {
            *remaining -= count;
        }
        Ok(count)
    }

    fn flush(&mut self) -> Result<(), FlushError> {
        self.state.flushes += 1;
        if self.flush_failures != 0 {
            self.flush_failures -= 1;
            Err(FlushError::Downstream)
        } else {
            Ok(())
        }
    }
}

#[derive(Debug)]
pub struct PrefixError<W> {
    sink: W,
    armed: bool,
}

impl<W> PrefixError<W> {
    pub fn new(sink: W) -> Self {
        Self { sink, armed: true }
    }
    pub fn sink(&self) -> &W {
        &self.sink
    }
}

impl<W: Writer> Writer for PrefixError<W> {
    fn write(&mut self, input: &[u8]) -> Result<usize, WriteError> {
        if self.armed && !input.is_empty() {
            self.armed = false;
            let accepted = self.sink.write(&input[..1])?;
            Err(WriteError {
                accepted,
                kind: WriteKind::Refused,
            })
        } else {
            self.sink.write(input)
        }
    }
    fn flush(&mut self) -> Result<(), FlushError> {
        self.sink.flush()
    }
}

#[derive(Debug)]
pub struct Buffered<W> {
    sink: W,
    bytes: [u8; 2],
    pending: usize,
}

impl<W: Writer> Buffered<W> {
    pub fn new(sink: W) -> Self {
        Self {
            sink,
            bytes: [0; 2],
            pending: 0,
        }
    }
    pub fn pending(&self) -> &[u8] {
        &self.bytes[..self.pending]
    }
    pub fn sink(&self) -> &W {
        &self.sink
    }

    fn retain_suffix(&mut self, sent: usize) {
        self.bytes.copy_within(sent..self.pending, 0);
        self.pending -= sent;
    }

    fn drain(&mut self) -> Result<(), WriteError> {
        match write_all(&mut self.sink, &self.bytes[..self.pending]) {
            Ok(()) => {
                self.pending = 0;
                Ok(())
            }
            Err(error) => {
                self.retain_suffix(error.accepted);
                Err(error)
            }
        }
    }

    pub fn into_flushed(mut self) -> Result<W, FinishError<W>> {
        match self.flush() {
            Ok(()) => Ok(self.sink),
            Err(error) => Err(FinishError {
                output: self,
                error,
            }),
        }
    }
}

impl<W: Writer> Writer for Buffered<W> {
    fn write(&mut self, input: &[u8]) -> Result<usize, WriteError> {
        if input.is_empty() {
            return Ok(0);
        }
        if self.pending == self.bytes.len() {
            self.drain().map_err(|error| WriteError {
                accepted: 0,
                kind: error.kind,
            })?;
        }
        let count = input.len().min(self.bytes.len() - self.pending);
        self.bytes[self.pending..self.pending + count].copy_from_slice(&input[..count]);
        self.pending += count;
        Ok(count)
    }
    fn flush(&mut self) -> Result<(), FlushError> {
        self.drain().map_err(FlushError::Drain)?;
        self.sink.flush()
    }
}

#[derive(Debug)]
pub struct FinishError<W> {
    pub output: Buffered<W>,
    pub error: FlushError,
}

#[derive(Debug)]
pub struct Completed<T, W> {
    pub value: T,
    pub sink: W,
}

#[derive(Debug)]
pub enum OutputError<W, E> {
    Body(E),
    Completion(FinishError<W>),
}

pub fn with_buffer<W: Writer, T, E>(
    mut output: Buffered<W>,
    body: impl FnOnce(&mut Buffered<W>) -> Result<T, E>,
) -> Result<Completed<T, W>, OutputError<W, E>> {
    // A body error drops the buffer without flushing pending bytes.
    let value = body(&mut output).map_err(OutputError::Body)?;
    match output.into_flushed() {
        Ok(sink) => Ok(Completed { value, sink }),
        Err(error) => {
            drop(value);
            Err(OutputError::Completion(error))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Clone, Copy, Debug)]
    struct Step {
        accepted: usize,
        error: bool,
    }

    // All single-attempt schedules: positive short successes followed by an
    // error (including a full accepted prefix), zero success, or full success.
    fn schedules(remaining: usize) -> Vec<Vec<Step>> {
        if remaining == 0 {
            return vec![vec![]];
        }
        let mut result = vec![vec![Step {
            accepted: 0,
            error: false,
        }]];
        for accepted in 0..=remaining {
            result.push(vec![Step {
                accepted,
                error: true,
            }]);
        }
        for accepted in 1..=remaining {
            for tail in schedules(remaining - accepted) {
                let mut steps = vec![Step {
                    accepted,
                    error: false,
                }];
                steps.extend(tail);
                result.push(steps);
            }
        }
        result
    }

    fn expected_attempt(steps: &[Step]) -> Result<(), WriteError> {
        let Some(last) = steps.last() else {
            return Ok(());
        };
        if last.error || last.accepted == 0 {
            Err(WriteError {
                accepted: steps.iter().map(|step| step.accepted).sum(),
                kind: if last.error {
                    WriteKind::Refused
                } else {
                    WriteKind::NoProgress
                },
            })
        } else {
            Ok(())
        }
    }

    #[derive(Debug)]
    struct Scheduled<'a> {
        input: &'a [u8],
        steps: VecDeque<Step>,
        bytes: Vec<u8>,
        calls: usize,
        flushes: usize,
    }

    impl<'a> Scheduled<'a> {
        fn new(input: &'a [u8], steps: &[Step]) -> Self {
            Self {
                input,
                steps: steps.iter().copied().collect(),
                bytes: vec![],
                calls: 0,
                flushes: 0,
            }
        }
    }

    impl Writer for Scheduled<'_> {
        fn write(&mut self, input: &[u8]) -> Result<usize, WriteError> {
            assert!(!input.is_empty(), "empty write_all must not call the sink");
            assert_eq!(
                input,
                &self.input[self.bytes.len()..self.bytes.len() + input.len()],
                "each offered slice must start at the actual unaccepted byte"
            );
            self.calls += 1;
            // After the scripted attempt, a healthy sink permits exact retry.
            let step = self.steps.pop_front().unwrap_or(Step {
                accepted: input.len(),
                error: false,
            });
            assert!(step.accepted <= input.len());
            self.bytes.extend_from_slice(&input[..step.accepted]);
            if step.error {
                Err(WriteError {
                    accepted: step.accepted,
                    kind: WriteKind::Refused,
                })
            } else {
                Ok(step.accepted)
            }
        }

        fn flush(&mut self) -> Result<(), FlushError> {
            self.flushes += 1;
            if self.flushes == 1 {
                Err(FlushError::Downstream)
            } else {
                Ok(())
            }
        }
    }

    // Includes NUL, high bytes and every cut through a multibyte UTF-8 scalar.
    const MESSAGE: [u8; 6] = [0, 255, 0xc3, 0xa9, b'\n', b'x'];

    #[test]
    fn every_short_attempt_preserves_exact_retry_suffix() {
        for len in 0..=MESSAGE.len() {
            let input = &MESSAGE[..len];
            for steps in schedules(len) {
                let mut sink = Scheduled::new(input, &steps);
                let result = write_all(&mut sink, input);
                assert_eq!(result, expected_attempt(&steps));
                assert_eq!(sink.calls, steps.len());
                assert!(sink.steps.is_empty());
                let cursor = match result {
                    Ok(()) => input.len(),
                    Err(error) => error.accepted,
                };
                assert_eq!(sink.bytes, input[..cursor]);
                write_all(&mut sink, &input[cursor..]).unwrap();
                assert_eq!(sink.bytes, input);
            }
        }
    }

    fn assert_prefix(output: &Buffered<Scheduled<'_>>, input: &[u8], cursor: usize) {
        let accepted: Vec<_> = output
            .sink()
            .bytes
            .iter()
            .chain(output.pending())
            .copied()
            .collect();
        assert_eq!(accepted, input[..cursor]);
    }

    #[test]
    fn buffered_retries_preserve_prefix_pending_and_progress_coordinates() {
        for len in 0..=MESSAGE.len() {
            let input = &MESSAGE[..len];
            // Enumerate the first pending-buffer drain, then repair the sink.
            for steps in schedules(len.min(2)) {
                let mut output = Buffered::new(Scheduled::new(input, &steps));
                let result = write_all(&mut output, input);
                let expected = if len > 2 {
                    expected_attempt(&steps).map_err(|error| WriteError {
                        accepted: 2, // Only the initial buffer, not its old drain.
                        kind: error.kind,
                    })
                } else {
                    Ok(())
                };
                assert_eq!(result, expected);
                let cursor = match result {
                    Ok(()) => input.len(),
                    Err(error) => error.accepted,
                };
                assert_prefix(&output, input, cursor);
                let calls = output.sink().calls;
                assert_eq!(output.write(&[]), Ok(0));
                assert_eq!(output.sink().calls, calls, "empty input must not drain");
                assert_prefix(&output, input, cursor);
                write_all(&mut output, &input[cursor..]).unwrap();
                assert_prefix(&output, input, input.len());
                loop {
                    match output.into_flushed() {
                        Ok(sink) => {
                            assert_eq!(sink.bytes, input);
                            assert!(sink.steps.is_empty());
                            assert_eq!(sink.flushes, 2);
                            break;
                        }
                        Err(failure) => {
                            assert_prefix(&failure.output, input, input.len());
                            match failure.error {
                                FlushError::Drain(error) => {
                                    assert!(len <= 2);
                                    assert_eq!(Err(error), expected_attempt(&steps));
                                }
                                FlushError::Downstream => {
                                    assert!(failure.output.pending().is_empty());
                                    assert_eq!(failure.output.sink().flushes, 1);
                                }
                            }
                            // Drain counts belong to this completion attempt,
                            // not the caller's already-complete input cursor.
                            output = failure.output;
                        }
                    }
                }
            }
        }
    }
}
