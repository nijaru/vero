import Base

# Affine refusal carrier and retry. `offer` is generic over an arbitrary kind:
# without traits or inference, every call re-supplies the quantity (`&1`) and
# type (`Slot`). The rejected value is the actual owner, and offering it again
# after capacity appears is an ordinary retry.

type Slot is Type:
  Slot{id: U32}

def offer(a, -A: Kind(a), n: Nat, s: A) -> Result<a, a, A, A>:
  match n:
    case 0n:
      Fail{s}
    case 1n+p:
      Done{s}

def take(r: Result<&1, &1, Slot, Slot>) -> U32:
  match r:
    case Fail{s}:
      match s:
        case Slot{id}:
          id
    case Done{s}:
      match s:
        case Slot{id}:
          U32.add(id, 100)

def retry(r: Result<&1, &1, Slot, Slot>) -> U32:
  match r:
    case Fail{s}:
      take(offer(&1, Slot, 1n, s))
    case Done{s}:
      take(Done{s})

def main() -> U32:
  s = {Slot{7} : Slot}
  retry(offer(&1, Slot, 0n, s))
