struct Stats {
  var accepted = 0
  var sum = 0
}

struct Config {
  let minimum: UInt8
  let enabled: Bool
}

enum Phase { case before, accepted }

final class Audit {
  private(set) var calls = 0

  func account(_ stats: inout Stats, _ config: Config, _ phase: Phase, _ value: UInt8) {
    calls += 1
    if phase == .accepted && config.enabled {
      stats.accepted += 1
      stats.sum += Int(value)
    }
  }
}

struct Report {
  let accepted: Int
  let sum: Int
  let checksum: Int
}

typealias Accounting = (inout Stats, Config, Phase, UInt8) -> Void

// A borrowing helper neither clones the frame nor transfers its lease.
func processItem(
  _ frame: borrowing Frame, stats: inout Stats, config: Config,
  account: Accounting, target: Bounded<Row>, output: Buffered
) throws -> Int {
  let record = try frame.decode()
  account(&stats, config, .before, record.value)
  switch target.insert(Row(record)) {
  case .accepted: break
  case .refused(let row, let cause): throw RowRefusal(item: row, cause: cause)
  }
  let step = writeAll(output, [record.value][...])
  if let error = step.error { throw Fault(error) }
  account(&stats, config, .accepted, record.value)
  return (0..<record.payload.count).reduce(0) { $0 + Int(record.payload[$1]) }
}

func process<P: RecordPredicate>(
  _ source: Framed, selection: P, stats: inout Stats, config: Config,
  account: Accounting, target: Bounded<Row>, output: Buffered
) throws -> Report {
  var checksum = 0
  while let frame = try nextSelected(source, selection) {
    checksum += try processItem(
      frame, stats: &stats, config: config, account: account,
      target: target, output: output)
  }
  return Report(accepted: stats.accepted, sum: stats.sum, checksum: checksum)
}

final class Processor {
  let source: Framed
  let config: Config
  let audit = Audit()
  private(set) var stats = Stats()

  init(source: Framed, config: Config) {
    self.source = source
    self.config = config
  }

  func run(target: Bounded<Row>, sink: any ProgressWriter) throws -> Completion<Report> {
    try withOutput(Output(sink)) { output in
      try process(
        source, selection: Selection(minimum: config.minimum), stats: &stats,
        config: config, account: audit.account, target: target, output: output)
    }
  }
}
