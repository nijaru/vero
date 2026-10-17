import Base

type Msg is Data:
  Msg{kind: U32, value: U32}

def main() -> U32:
  m = {Msg{1, 20} : Msg}
  match m:
    case Msg{k, v}:
      U32.add(k, v)
