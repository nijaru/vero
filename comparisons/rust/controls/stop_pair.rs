use std::slice::GetDisjointMutError;

struct Bike {
    number: u32,
    service_tag: Vec<u8>,
}

type Stop = Option<Bike>;

#[derive(Debug, PartialEq)]
enum Error {
    InvalidPair,
    NoBike,
    DockOccupied,
}

fn move_bike(departure: &mut Stop, arrival: &mut Stop) -> Result<(), Error> {
    if arrival.is_some() {
        return Err(Error::DockOccupied);
    }
    *arrival = Some(departure.take().ok_or(Error::NoBike)?);
    Ok(())
}

fn trip(stops: &mut [Stop], from: usize, to: usize) -> Result<(), Error> {
    let [departure, arrival] = stops
        .get_disjoint_mut([from, to])
        .map_err(|_| Error::InvalidPair)?;
    move_bike(departure, arrival)
}

fn main() {
    let mut stops = [
        None,
        Some(Bike {
            number: 42,
            service_tag: vec![b'Y'],
        }),
        Some(Bike {
            number: 17,
            service_tag: vec![b'X'],
        }),
        None,
    ];
    let original = stops[2].as_ref().unwrap().service_tag.as_ptr();
    assert_eq!(trip(&mut stops, 2, 2), Err(Error::InvalidPair));
    assert_eq!(trip(&mut stops, 2, 1), Err(Error::DockOccupied));
    assert!(matches!(
        stops.get_disjoint_mut([0, 4]),
        Err(GetDisjointMutError::IndexOutOfBounds)
    ));
    assert!(matches!(
        stops.get_disjoint_mut([0, 0]),
        Err(GetDisjointMutError::OverlappingIndices)
    ));
    assert_eq!(stops[1].as_ref().unwrap().number, 42);
    assert_eq!(stops[2].as_ref().unwrap().number, 17);
    trip(&mut stops, 2, 0).unwrap();
    assert_eq!(trip(&mut stops, 2, 3), Err(Error::NoBike));
    assert_eq!(stops[0].as_ref().unwrap().service_tag.as_ptr(), original);
    trip(&mut stops, 0, 2).unwrap();
    let bike = stops[2].as_ref().unwrap();
    assert_eq!(
        (bike.number, bike.service_tag.as_slice()),
        (17, b"X".as_slice())
    );
    assert_eq!(bike.service_tag.as_ptr(), original);
}
