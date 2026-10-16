import gleam/option.{type Option}

pub type Cell(a)

pub type Ticket

pub type File

@external(erlang, "beam_host", "cell_new")
pub fn cell(value: a) -> Cell(a)

@external(erlang, "beam_host", "cell_get")
pub fn get(cell: Cell(a)) -> a

@external(erlang, "beam_host", "cell_put")
pub fn put(cell: Cell(a), value: a) -> Nil

@external(erlang, "beam_host", "ticket")
pub fn ticket() -> Ticket

@external(erlang, "beam_host", "copy")
pub fn copy(bytes: BitArray) -> BitArray

@external(erlang, "beam_host", "open")
pub fn open(path: String) -> Result(File, Nil)

@external(erlang, "beam_host", "read")
pub fn read(file: File, count: Int) -> Result(Option(BitArray), Nil)

@external(erlang, "beam_host", "close")
pub fn close(file: File) -> Nil

@external(erlang, "beam_host", "stdin")
pub fn stdin() -> File

@external(erlang, "beam_host", "write")
pub fn write(bytes: BitArray) -> Result(Nil, Nil)

@external(erlang, "beam_host", "diagnostic")
pub fn diagnostic(bytes: BitArray) -> Nil

@external(erlang, "beam_host", "arguments")
pub fn arguments() -> List(String)

@external(erlang, "beam_host", "halt")
pub fn halt(status: Int) -> Nil

@external(erlang, "beam_host", "start")
pub fn start(main: fn() -> Nil) -> Nil
