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

/// Errors carry progress in this call's input, not in any previous input.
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

    #[derive(Debug)]
    struct Scripted {
        call: usize,
        bytes: Vec<u8>,
        zero: bool,
    }
    impl Writer for Scripted {
        fn write(&mut self, input: &[u8]) -> Result<usize, WriteError> {
            self.call += 1;
            if self.zero {
                return Ok(0);
            }
            self.bytes.push(input[0]);
            if self.call == 2 {
                Err(WriteError {
                    accepted: 1,
                    kind: WriteKind::Refused,
                })
            } else {
                Ok(1)
            }
        }
        fn flush(&mut self) -> Result<(), FlushError> {
            Ok(())
        }
    }

    #[test]
    fn earlier_success_and_error_prefix_both_count() {
        let sink = Scripted {
            call: 0,
            bytes: vec![],
            zero: false,
        };
        let mut output = Buffered::new(sink);
        write_all(&mut output, &[10, 20]).unwrap();
        let failure = output.into_flushed().unwrap_err();
        assert_eq!(
            failure.error,
            FlushError::Drain(WriteError {
                accepted: 2,
                kind: WriteKind::Refused,
            })
        );
        assert!(failure.output.pending().is_empty());
        let sink = failure.output.into_flushed().unwrap();
        assert_eq!(sink.bytes, [10, 20]);
    }

    #[test]
    fn zero_progress_is_not_a_loop_and_new_input_is_not_accepted_on_drain_error() {
        let sink = Scripted {
            call: 0,
            bytes: vec![],
            zero: true,
        };
        let mut output = Buffered::new(sink);
        write_all(&mut output, &[10, 20]).unwrap();
        let error = output.write(&[30]).unwrap_err();
        assert_eq!(
            error,
            WriteError {
                accepted: 0,
                kind: WriteKind::NoProgress
            }
        );
        assert_eq!(output.pending(), [10, 20]);
    }
}
