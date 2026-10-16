type 'a t
type 'a lease

val create : 'a -> 'a t
val checkout : 'a t -> 'a lease option
val get : 'a lease -> 'a
(* Explicit scope cleanup; repeated release is harmless, use after release fails. *)
val release : 'a lease -> unit
val detach : 'a lease -> 'a
(* Remove the free resource; fails if a lease is outstanding. *)
val dispose : 'a t -> 'a
val checkouts : 'a t -> int
val returns : 'a t -> int
