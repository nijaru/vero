import comparison/host.{type Cell}
import gleam/list

pub type Refused(a) {
  Policy(item: a)
}

pub opaque type Store(a) {
  Store(cell: Cell(State(a)))
}

type State(a) {
  State(limit: Int, count: Int, reversed: List(a))
}

pub fn new(limit: Int) -> Store(a) {
  Store(host.cell(State(limit, 0, [])))
}

pub fn insert(store: Store(a), item: a) -> Result(Nil, Refused(a)) {
  let state = host.get(store.cell)
  case state.count >= state.limit {
    True -> Error(Policy(item))
    False -> {
      host.put(
        store.cell,
        State(state.limit, state.count + 1, [item, ..state.reversed]),
      )
      Ok(Nil)
    }
  }
}

pub fn items(store: Store(a)) -> List(a) {
  host.get(store.cell).reversed |> list.reverse
}
