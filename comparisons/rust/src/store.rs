use std::collections::TryReserveError;

use crate::source::Record;

#[derive(Debug)]
pub struct Row {
    pub value: u8,
    pub payload: Vec<u8>,
}

pub fn own(record: &Record<'_>) -> Result<Row, TryReserveError> {
    let mut payload = Vec::new();
    payload.try_reserve_exact(record.payload.len())?;
    payload.extend_from_slice(record.payload);
    Ok(Row {
        value: record.value,
        payload,
    })
}

#[derive(Debug)]
pub enum Cause {
    Allocation(TryReserveError),
    Policy,
}

#[derive(Debug)]
pub struct Refused<T> {
    pub item: T,
    pub cause: Cause,
}

pub trait Store<T> {
    fn insert(&mut self, item: T) -> Result<(), Refused<T>>;
}

pub struct Bounded<T> {
    items: Vec<T>,
    limit: usize,
}

impl<T> Bounded<T> {
    pub fn new(limit: usize) -> Self {
        Self {
            items: Vec::new(),
            limit,
        }
    }
    pub fn items(&self) -> &[T] {
        &self.items
    }
}

impl<T> Store<T> for Bounded<T> {
    fn insert(&mut self, item: T) -> Result<(), Refused<T>> {
        if self.items.len() == self.limit {
            return Err(Refused {
                item,
                cause: Cause::Policy,
            });
        }
        if let Err(error) = self.items.try_reserve(1) {
            return Err(Refused {
                item,
                cause: Cause::Allocation(error),
            });
        }
        self.items.push(item);
        Ok(())
    }
}
