import comparison/host.{type Cell, type Ticket}

pub type Slot(a) {
  Free(a)
  Held(Ticket)
  Closed
}

pub type State(a) {
  State(slot: Slot(a), checkouts: Int, returns: Int)
}

pub opaque type Pool(a) {
  Pool(cell: Cell(State(a)))
}

pub opaque type Lease(a) {
  Lease(pool: Pool(a), ticket: Ticket, item: a)
}

pub fn new(item: a) -> Pool(a) {
  Pool(host.cell(State(Free(item), 0, 0)))
}

pub fn state(pool: Pool(a)) -> State(a) {
  host.get(pool.cell)
}

pub fn checkout(pool: Pool(a)) -> Result(Lease(a), Nil) {
  let state = state(pool)
  case state.slot {
    Free(item) -> {
      let ticket = host.ticket()
      host.put(
        pool.cell,
        State(Held(ticket), state.checkouts + 1, state.returns),
      )
      Ok(Lease(pool, ticket, item))
    }
    _ -> Error(Nil)
  }
}

pub fn get(lease: Lease(a)) -> a {
  let assert Held(ticket) = state(lease.pool).slot
  let assert True = ticket == lease.ticket
  lease.item
}

pub fn release(lease: Lease(a)) -> Nil {
  let item = get(lease)
  let state = state(lease.pool)
  host.put(
    lease.pool.cell,
    State(Free(item), state.checkouts, state.returns + 1),
  )
}

pub fn close(pool: Pool(a)) -> Nil {
  let state = state(pool)
  let assert Free(_) = state.slot
  host.put(pool.cell, State(Closed, state.checkouts, state.returns))
}

// This scope handles ordinary typed results. A process crash reclaims its private
// ETS tables; it is not a deterministic destructor for arbitrary external values.
pub fn with_lease(pool: Pool(a), body: fn(Lease(a)) -> b) -> b {
  let assert Ok(lease) = checkout(pool)
  let value = body(lease)
  release(lease)
  value
}

pub fn reusable(pool: Pool(a)) -> Bool {
  case checkout(pool) {
    Ok(lease) -> {
      release(lease)
      True
    }
    Error(_) -> False
  }
}
