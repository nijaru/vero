#![forbid(unsafe_code)]

use rust_comparison::processing::{Error, checksum};
use rust_comparison::source::{Framed, Message, Pool, Record, Source};

// Checked once under these bounds: no concrete Frame, Copy, Clone, 'static,
// equality constraint or specialization in the implementation.
fn next_selected<'s, S: Source, F>(
    source: &'s mut S,
    select: &F,
) -> Result<Option<S::Item<'s>>, Error>
where
    F: Fn(&Record<'_>) -> bool,
{
    loop {
        match source.next().map_err(Error::Read)? {
            Some(item) => {
                let record = item.decode().map_err(Error::Parse)?;
                if select(&record) {
                    return Ok(Some(item));
                }
            }
            None => return Ok(None),
        }
    }
}

// Forwarding must preserve the family-item return, not just a frame count.
fn forwarded<'s, S: Source, F>(source: &'s mut S, select: &F) -> Result<Option<S::Item<'s>>, Error>
where
    F: Fn(&Record<'_>) -> bool,
{
    next_selected(source, select)
}

fn main() {
    let input = [2, 0, 3, 2, 1, 10, 2, 0, 4, 2, 1, 20, 1, 1, 2, 1, 30];
    let mut backing = [0; 4];
    let mut pool = Pool::new(backing.as_mut_slice());
    {
        let mut source = Framed::new(&input, &mut pool);
        let minimum = 10;
        let select = |record: &Record<'_>| record.kind == 1 && record.value >= minimum;
        {
            let first = forwarded(&mut source, &select).unwrap().unwrap();
            let record = first.decode().unwrap();
            assert_eq!(record.value, 10);
            assert_eq!(checksum(record.payload), 11);
        }
        {
            let second = forwarded(&mut source, &select).unwrap().unwrap();
            assert_eq!(second.decode().unwrap().payload, &[1, 20]);
        }
        assert!(matches!(
            forwarded(&mut source, &select),
            Err(Error::Parse(_))
        ));
        {
            let third = forwarded(&mut source, &select).unwrap().unwrap();
            assert_eq!(third.decode().unwrap().payload, &[1, 30]);
        }
        assert!(forwarded(&mut source, &select).unwrap().is_none());
        assert_eq!(source.frames(), 6);
    }
    {
        let mut again = pool.checkout().unwrap();
        again.get_mut()[3] = 99;
    }
    assert_eq!(pool.counts(), (7, 7));
    println!("returning filter: accepted [10, 20, 30]; frames 6; checkouts/returns 7/7");
}
