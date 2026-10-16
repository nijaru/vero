type 'a t = {
  mutable free : 'a option;
  mutable closed : bool;
  mutable checkouts : int;
  mutable returns : int;
}

type 'a lease = { pool : 'a t; mutable item : 'a option }

let create item =
  { free = Some item; closed = false; checkouts = 0; returns = 0 }

let checkout pool =
  if pool.closed then invalid_arg "disposed pool";
  match pool.free with
  | None -> None
  | Some item ->
      let lease = { pool; item = Some item } in
      pool.free <- None;
      pool.checkouts <- pool.checkouts + 1;
      Some lease

let get lease =
  match lease.item with
  | Some item -> item
  | None -> invalid_arg "released lease"

let release lease =
  match lease.item with
  | None -> ()
  | Some item ->
      lease.pool.free <- Some item;
      lease.item <- None;
      lease.pool.returns <- lease.pool.returns + 1

let detach lease =
  let item = get lease in
  lease.item <- None;
  item

let dispose pool =
  if pool.closed then invalid_arg "disposed pool";
  match pool.free with
  | None -> invalid_arg "pool has no free resource"
  | Some item ->
      pool.free <- None;
      pool.closed <- true;
      item

let checkouts pool = pool.checkouts
let returns pool = pool.returns
