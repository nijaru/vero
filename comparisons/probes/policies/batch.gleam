import gleam/result

pub type Rule {
  Minimum(Int)
  Budget(Int)
}

type Summary {
  Summary(count: Int, sum: Int)
}

type Overflow {
  Overflow(row: Int, partial: Summary, continuing: List(Rule))
}

fn decide(plan: List(Rule), value: Int) -> #(Bool, List(Rule)) {
  case plan {
    [] -> #(True, [])
    [Minimum(n), ..] if value < n -> #(False, plan)
    [Budget(0), ..] -> #(False, plan)
    [Budget(n), ..rest] -> {
      let #(keep, tail) = decide(rest, value)
      #(keep, [Budget(n - 1), ..tail])
    }
    [rule, ..rest] -> {
      let #(keep, tail) = decide(rest, value)
      #(keep, [rule, ..tail])
    }
  }
}

fn checked_add(summary: Summary, value: Int, max: Int) -> Result(Summary, Nil) {
  case value <= max - summary.sum {
    True -> Ok(Summary(summary.count + 1, summary.sum + value))
    False -> Error(Nil)
  }
}

fn scan(
  values: List(Int),
  plan: List(Rule),
  max: Int,
  row: Int,
  summary: Summary,
) -> Result(#(Summary, List(Rule)), Overflow) {
  case values {
    [] -> Ok(#(summary, plan))
    [value, ..rest] -> {
      let #(keep, next) = decide(plan, value)
      case keep {
        False -> scan(rest, next, max, row + 1, summary)
        True -> {
          use updated <- result.try(
            checked_add(summary, value, max)
            |> result.replace_error(Overflow(row, summary, next)),
          )
          scan(rest, next, max, row + 1, updated)
        }
      }
    }
  }
}

fn summarize(values: List(Int), plan: List(Rule), max: Int) {
  scan(values, plan, max, 1, Summary(0, 0))
}

pub fn main() -> Nil {
  let max = 18_446_744_073_709_551_615
  let primary = [Minimum(1), Budget(2)]
  let audit = [Budget(2), Minimum(2)]
  let assert Ok(#(Summary(0, 0), audit)) = summarize([1], audit, max)
  let assert Error(Overflow(2, Summary(1, sum), primary)) =
    summarize([max, 1, 9], primary, max)
  assert sum == max
  let assert Ok(#(Summary(0, 0), _)) = summarize([7], primary, max)
  let assert Ok(#(Summary(1, 7), _)) = summarize([7], audit, max)
  Nil
}
