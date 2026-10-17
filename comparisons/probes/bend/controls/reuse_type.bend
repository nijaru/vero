import Base

type Slot is Type:
  Slot{id: U32}

def use(s: Slot) -> U32:
  match s:
    case Slot{id}:
      id

def main() -> U32:
  s = {Slot{7} : Slot}
  U32.add(use(s), use(s))
