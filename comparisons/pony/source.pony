class Pool
  // Exactly four logical cells; the Array allocator may round physical capacity.
  var _free: (Array[U8] | None) = Array[U8].init(0, 4)
  var closed: Bool = false
  var checkouts: USize = 0
  var returns: USize = 0
  var ticket: USize = 0

  fun available(): Bool => not closed and not (_free is None)

  fun ref checkout(): Lease ? =>
    if not available() then error end
    let backing = _free as Array[U8]
    _free = None
    checkouts = checkouts + 1; ticket = ticket + 1
    Lease(this, backing, ticket)

  fun ref release(backing: Array[U8], generation: USize) ? =>
    if closed or not (_free is None) or (generation != ticket) then error end
    _free = backing; returns = returns + 1

  fun ref close(): Array[U8] ? =>
    if not available() then error end
    let backing = _free as Array[U8]
    _free = None
    closed = true
    backing

class Lease
  let pool: Pool
  let backing: Array[U8]
  let generation: USize
  var live: Bool = true
  new create(p: Pool, b: Array[U8], g: USize) => pool = p; backing = b; generation = g
  fun check() ? =>
    if not live or pool.available() or pool.closed or (pool.ticket != generation) then error end
  fun at(i: USize): U8 ? => check()?; backing(i)?
  fun ref put(i: USize, b: U8) ? => check()?; backing(i)? = b
  fun ref release() ? => check()?; pool.release(backing, generation)?; live = false

interface ref Message
  fun ref decode(): (Decoded | String)
  fun ref release() ?

class Decoded
  let kind: U8
  let value: U8
  let payload: Lease
  new create(k: U8, v: U8, p: Lease) => kind = k; value = v; payload = p
  fun checksum(): USize ? => payload.at(0)?.usize() + payload.at(1)?.usize()

class Frame is Message
  let lease: Lease
  let length: USize
  new create(l: Lease, n: USize) => lease = l; length = n
  fun ref decode(): (Decoded | String) =>
    if length != 2 then return "WrongLength" end
    try Decoded(lease.at(0)?, lease.at(1)?, lease) else "InvalidLease" end
  fun ref release() ? => lease.release()?

interface ref Source[A: Message ref]
  fun ref next(): (A | None | String)

class Framed is Source[Frame]
  let input: Array[U8]
  let pool: Pool
  var cursor: USize = 0
  var frames: USize = 0
  new create(bytes: Array[U8], p: Pool) => input = bytes; pool = p
  fun ref next(): (Frame | None | String) =>
    if cursor == input.size() then return None end
    try
      let length = input(cursor)?.usize()
      cursor = cursor + 1
      let lease = pool.checkout()?
      if length > 4 then lease.release()?; return "TooLong" end
      if length > (input.size() - cursor) then lease.release()?; return "Truncated" end
      var i: USize = 0
      while i < length do lease.put(i, input(cursor + i)?)?; i = i + 1 end
      cursor = cursor + length; frames = frames + 1
      Frame(lease, length)
    else "NoBuffer"
    end

primitive Select[A: Message ref]
  // Returns the selected resource, rather than a decoded or copied substitute.
  fun apply(source: Source[A], predicate: {(Decoded box): Bool} box): (A | None | String) =>
    while true do
      match source.next()
      | let item: A =>
        match item.decode()
        | let record: Decoded =>
          if predicate(record) then return item end
        | let fault: String =>
          try item.release()? end
          return fault
        end
        try item.release()? else return "InvalidLease" end
      | let fault: String => return fault
      | None => return None
      end
    end
    None
