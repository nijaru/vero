# Wrapping map/reduce in Bend's divide-and-conquer model.
import Base

def square_scaled(x: U32, factor: U32) -> U32:
  +y = U32.mul(x, factor)
  U32.mul(y, y)

def n_items(+depth: Nat) -> U32:
  match depth:
    case 0n:
      1
    case 1n+p:
      U32.mul(2, n_items(p))

def square_sum(+depth: Nat, +start: U32, +factor: U32) -> U32:
  match depth:
    case 0n:
      square_scaled(U32.mul(start, 2527312103), factor)
    case 1n+p:
      +offset = n_items(p)
      a b = square_sum(p, start, factor) square_sum(p, U32.add(start, offset), factor)
      U32.add(a, b)

def main() -> IO(Unit):
  IO.print(U32.show(square_sum!(10n, 0, 2654435769)))
