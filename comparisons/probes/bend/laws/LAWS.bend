import Base
import ../refusal.bend as Recovery

# Claims about the existing Bend refusal/retry program, not compiled Vero.
law refusal_returns_input:
  for -a: Quant
  for -A: Kind(a)
  for item: A
  {Recovery.offer(a, A, 0n, item) == Fail{item} : Result<a, a, A, A>}

law capacity_returns_input:
  for -a: Quant
  for -A: Kind(a)
  for spare: Nat
  for item: A
  {Recovery.offer(a, A, 1n+spare, item) == Done{item} : Result<a, a, A, A>}

law refused_item_is_retried:
  for id: U32
  {Recovery.retry(Recovery.offer(&1, Recovery.Slot, 0n, Recovery.Slot{id})) == U32.add(id, 100) : U32}
