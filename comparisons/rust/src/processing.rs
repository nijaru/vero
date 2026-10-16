use std::collections::TryReserveError;

use crate::source::{Message, ParseError, ReadError, Record, Source};
use crate::store::{self, Refused, Row, Store};
use crate::writer::{self, Buffered, Completed, OutputError, WriteError, Writer};

#[derive(Debug)]
pub enum Error {
    Read(ReadError),
    Parse(ParseError),
    Own(TryReserveError),
    Refused(Refused<Row>),
    Write(WriteError),
}

#[derive(Debug, Default)]
pub struct Stats {
    pub accepted: usize,
    pub sum: u64,
}
#[derive(Debug, Default)]
pub struct Audit {
    pub calls: usize,
}
#[derive(Debug)]
pub struct Config {
    pub minimum: u8,
    pub enabled: bool,
}
pub enum Phase {
    Before,
    Accepted,
}
#[derive(Debug)]
pub struct Report {
    pub accepted: usize,
    pub sum: u64,
    pub checksum: u64,
}

/// Nominal accounting is ordinary stable Rust. The FnMut boundary uses an adapter.
pub struct Accounting<'a> {
    pub audit: &'a mut Audit,
}
impl Accounting<'_> {
    pub fn call(&mut self, stats: &mut Stats, config: &Config, phase: Phase, value: u8) {
        self.audit.calls += 1;
        if matches!(phase, Phase::Accepted) && config.enabled {
            stats.accepted += 1;
            stats.sum += u64::from(value);
        }
    }
}

pub fn at_least(minimum: u8) -> impl Fn(u8) -> bool {
    move |value| value >= minimum
}

pub fn checksum(payload: &[u8]) -> u64 {
    payload.iter().map(|&byte| u64::from(byte)).sum()
}

/// Stable route: process the unknown lending item inside each iteration.
/// This does NOT qualify returning an accepted S::Item from a retrying filter.
pub fn process<S, B, W, F, A>(
    source: &mut S,
    stats: &mut Stats,
    config: &Config,
    mut account: A,
    select: F,
    target: &mut B,
    output: &mut Buffered<W>,
) -> Result<Report, Error>
where
    S: Source,
    B: Store<Row>,
    W: Writer,
    F: Fn(&Record<'_>) -> bool,
    A: FnMut(&mut Stats, &Config, Phase, u8),
{
    let mut total = 0;
    while let Some(item) = source.next().map_err(Error::Read)? {
        let record = item.decode().map_err(Error::Parse)?;
        if !select(&record) {
            continue;
        }
        account(stats, config, Phase::Before, record.value);

        target
            .insert(store::own(&record).map_err(Error::Own)?)
            .map_err(Error::Refused)?;

        writer::write_all(output, &[record.value]).map_err(Error::Write)?;
        account(stats, config, Phase::Accepted, record.value);

        total += checksum(record.payload);
    }
    Ok(Report {
        accepted: stats.accepted,
        sum: stats.sum,
        checksum: total,
    })
}

pub struct Processor<S> {
    source: S,
    stats: Stats,
    audit: Audit,
    config: Config,
}

impl<S: Source> Processor<S> {
    pub fn new(source: S, config: Config) -> Self {
        Self {
            source,
            stats: Stats::default(),
            audit: Audit::default(),
            config,
        }
    }
    pub fn source(&self) -> &S {
        &self.source
    }
    pub fn stats(&self) -> &Stats {
        &self.stats
    }
    pub fn audit_calls(&self) -> usize {
        self.audit.calls
    }

    pub fn run<B: Store<Row>, W: Writer>(
        &mut self,
        target: &mut B,
        sink: W,
    ) -> Result<Completed<Report, W>, OutputError<W, Error>> {
        writer::with_buffer(Buffered::new(sink), move |output| {
            let minimum = at_least(self.config.minimum);
            let select = |record: &Record<'_>| record.kind == 1 && minimum(record.value);
            let mut accounting = Accounting {
                audit: &mut self.audit,
            };

            process(
                &mut self.source,
                &mut self.stats,
                &self.config,
                |stats, config, phase, value| accounting.call(stats, config, phase, value),
                select,
                target,
                output,
            )
        })
    }
}
