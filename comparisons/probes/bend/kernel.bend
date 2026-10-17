import Base

# Shared selection kernel (comparisons/probes/README.md) in Bend 2.
#
# Msg is Data: reusable, so accounting may read both fields again. Slot is Type:
# affine, so a selected or rejected slot is destroyed by the pattern match that
# opens it. There is no borrow type, so selection consumes the whole owner.

type Msg is Data:
  Msg{kind: U32, value: U32}

type Slot is Type:
  Slot{msg: Msg}

type Tally is Data:
  Tally{count: U32, sum: U32, kinds: U32, calls: U32}

def zero() -> Tally:
  Tally{0, 0, 0, 0}

def slots() -> List<&1, Slot>:
  [{Slot{Msg{0, 3}} : Slot}, {Slot{Msg{1, 10}} : Slot}, {Slot{Msg{1, 20}} : Slot}]

# Accounting is an ordinary def called twice per accepted message.
def account(t: Tally) -> Tally:
  match t:
    case Tally{c, s, ks, n}:
      Tally{c, s, ks, U32.inc(n)}

# Both payload fields are read after accounting.
def add_fields(t: Tally, k: U32, v: U32) -> Tally:
  match t:
    case Tally{c, s, ks, n}:
      Tally{U32.inc(c), U32.add(s, v), U32.add(ks, k), n}

def accept(t: Tally, m: Msg) -> Tally:
  match m:
    case Msg{+k, +v}:
      add_fields(account(account(t)), k, v)

# A computed Bool cannot be matched directly, so selection needs this helper.
def decide(sel: Bool, t: Tally, k: U32, v: U32) -> Tally:
  match sel:
    case True{}:
      accept(t, {Msg{k, v} : Msg})
    case False{}:
      t

def each(+min: U32, xs: List<&1, Slot>) -> Tally:
  match xs:
    case Nil{}:
      zero()
    case Con{h, t}:
      match h:
        case Slot{m}:
          match m:
            case Msg{+k, +v}:
              decide(Bool.and(U32.is_eq(k, 1), U32.is_ge(v, min)), each(min, t), k, v)

def main() -> Tally & Tally:
  (each(10, slots()), each(20, slots()))
