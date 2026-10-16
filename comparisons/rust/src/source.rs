/// A single reusable owner. A live lease exclusively borrows the pool itself.
#[derive(Debug)]
pub struct Pool<T> {
    free: Option<T>,
    checkouts: usize,
    returns: usize,
}

impl<T> Pool<T> {
    pub fn new(item: T) -> Self {
        Self {
            free: Some(item),
            checkouts: 0,
            returns: 0,
        }
    }

    pub fn checkout(&mut self) -> Option<Lease<'_, T>> {
        let item = self.free.take()?;
        self.checkouts += 1;
        Some(Lease {
            pool: self,
            item: Some(item),
        })
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.checkouts, self.returns)
    }
}

#[derive(Debug)]
pub struct Lease<'p, T> {
    pool: &'p mut Pool<T>,
    item: Option<T>,
}

impl<T> Lease<'_, T> {
    pub fn get(&self) -> &T {
        // Only detach and Drop empty the slot, and neither permits another call.
        self.item.as_ref().expect("live lease")
    }

    pub fn get_mut(&mut self) -> &mut T {
        self.item.as_mut().expect("live lease")
    }

    pub fn detach(mut self) -> T {
        self.item.take().expect("live lease")
    }
}

impl<T> Drop for Lease<'_, T> {
    fn drop(&mut self) {
        if let Some(item) = self.item.take() {
            self.pool.free = Some(item);
            self.pool.returns += 1;
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    NoBuffer,
    TooLong,
    Truncated,
}
#[derive(Debug, PartialEq, Eq)]
pub enum ParseError {
    WrongLength,
}

#[derive(Debug)]
pub struct Record<'a> {
    pub kind: u8,
    pub value: u8,
    pub payload: &'a [u8],
}

/// A free helper retains the data origin, not the helper's local slice slot.
pub fn decode(bytes: &[u8]) -> Result<Record<'_>, ParseError> {
    if bytes.len() != 2 {
        return Err(ParseError::WrongLength);
    }
    Ok(Record {
        kind: bytes[0],
        value: bytes[1],
        payload: bytes,
    })
}

pub trait Message {
    fn decode(&self) -> Result<Record<'_>, ParseError>;
}

pub trait Source {
    type Item<'a>: Message
    where
        Self: 'a;
    fn next(&mut self) -> Result<Option<Self::Item<'_>>, ReadError>;
}

#[derive(Debug)]
pub struct Frame<'call, 'data> {
    lease: Lease<'call, &'data mut [u8]>,
    length: usize,
}

impl Message for Frame<'_, '_> {
    fn decode(&self) -> Result<Record<'_>, ParseError> {
        // Reborrow through the frame; never export the embedded 'data origin.
        decode(&self.lease.get()[..self.length])
    }
}

pub struct Framed<'input, 'pool, 'data> {
    input: &'input [u8],
    cursor: usize,
    pool: &'pool mut Pool<&'data mut [u8]>,
    frames: usize,
}

impl<'input, 'pool, 'data> Framed<'input, 'pool, 'data> {
    pub fn new(input: &'input [u8], pool: &'pool mut Pool<&'data mut [u8]>) -> Self {
        Self {
            input,
            cursor: 0,
            pool,
            frames: 0,
        }
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn frames(&self) -> usize {
        self.frames
    }
}

impl<'data> Source for Framed<'_, '_, 'data> {
    type Item<'a>
        = Frame<'a, 'data>
    where
        Self: 'a;

    fn next(&mut self) -> Result<Option<Self::Item<'_>>, ReadError> {
        if self.cursor == self.input.len() {
            return Ok(None);
        }
        let length = usize::from(self.input[self.cursor]);
        self.cursor += 1;
        let mut lease = self.pool.checkout().ok_or(ReadError::NoBuffer)?;
        let target = lease.get_mut();
        if length > target.len() {
            return Err(ReadError::TooLong);
        }
        if length > self.input.len() - self.cursor {
            return Err(ReadError::Truncated);
        }
        target[..length].copy_from_slice(&self.input[self.cursor..self.cursor + length]);
        self.cursor += length;
        self.frames += 1;
        Ok(Some(Frame { lease, length }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detach_transfers_the_actual_nonstatic_resource() {
        let mut backing = [0; 4];
        let address = backing.as_ptr();
        {
            let mut pool = Pool::new(backing.as_mut_slice());
            let detached = pool.checkout().unwrap().detach();
            assert!(pool.checkout().is_none());
            assert_eq!(address, detached.as_ptr());
            detached[0] = 7;
            assert_eq!(pool.counts(), (1, 0));
        }
        assert_eq!(backing[0], 7);
    }
}
