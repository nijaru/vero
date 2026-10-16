type cause = Policy
type 'a refused = { item : 'a; cause : cause }
type 'a t
val create : int -> 'a t
val insert : 'a t -> 'a -> (unit, 'a refused) result
val items : 'a t -> 'a list

type row = { value : int; payload : bytes }
val own : Source.record -> row
