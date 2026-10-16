import Foundation

#if canImport(Darwin)
  import Darwin
#else
  import Glibc
#endif

let inputLimit = 1 << 20

func readInput(_ fd: Int32, bound: Int? = nil) throws -> [UInt8] {
  var result: [UInt8] = []
  var chunk = [UInt8](repeating: 0, count: 8192)
  while true {
    let amount = min(chunk.count, bound.map { $0 + 1 - result.count } ?? chunk.count)
    if amount == 0 { throw Fault("too large") }
    let n = chunk.withUnsafeMutableBytes { read(fd, $0.baseAddress, amount) }
    if n < 0 {
      if errno == EINTR { continue }
      throw Fault("io error")
    }
    if n == 0 { return result }
    result.append(contentsOf: chunk.prefix(n))
    if let bound, result.count > bound { throw Fault("too large") }
  }
}

func readFile(_ path: String) throws -> [UInt8] {
  let fd = open(path, O_RDONLY)
  guard fd >= 0 else { throw Fault("io error") }
  defer { _ = close(fd) }
  return try readInput(fd, bound: inputLimit)
}

func writeHost(_ fd: Int32, _ bytes: [UInt8]) throws {
  try bytes.withUnsafeBytes { raw in
    var done = 0
    while done < raw.count {
      let n = write(fd, raw.baseAddress!.advanced(by: done), raw.count - done)
      if n < 0 && errno == EINTR { continue }
      guard n > 0 else { throw Fault("io error") }
      done += n
    }
  }
}

private func valueLine(_ records: borrowing Records, _ key: String) -> [UInt8]? {
  guard let entry = records.find(key) else { return nil }
  return Array(entry.value) + [10]  // output serialization, not retained input storage
}

func recordsCommand(_ command: String, _ path: String, _ key: String?) throws -> Int32 {
  let records = try Records(readFile(path))
  var output: [UInt8] = []
  switch command {
  case "records":
    output += Array("\(records.count)\n".utf8)
    for i in 0..<records.count { output += records.entry(i).key + [10] }
  case "query":
    guard let value = valueLine(records, key!) else { return 3 }
    output = value
  case "recover":
    guard let first = valueLine(records, "a") else { return 3 }
    output += first
    var bytes = records.intoBytes()
    guard bytes.count > 2 else { throw Fault("io error") }
    bytes[2] = 110
    let reparsed = try Records(consume bytes)
    guard let second = valueLine(reparsed, "a") else { return 3 }
    output += second
  default: throw Fault("io error")
  }
  try writeHost(STDOUT_FILENO, output)
  return 0
}

func runCLI(_ args: [String]) -> Int32 {
  signal(SIGPIPE, SIG_IGN)
  do {
    guard args.count >= 3 else { throw Fault("io error") }
    if args[1] == "pipeline" {
      let observation = try runPipeline(args[2], readInput(STDIN_FILENO))
      let data = try JSONSerialization.data(withJSONObject: observation, options: [.sortedKeys])
      try writeHost(STDOUT_FILENO, Array(data) + [10])
      return 0
    }
    guard ["records", "query", "recover"].contains(args[1]),
      args[1] != "query" || args.count == 4
    else { throw Fault("io error") }
    return try recordsCommand(args[1], args[2], args.count > 3 ? args[3] : nil)
  } catch let error as ParseFailure {
    try? writeHost(STDERR_FILENO, Array("\(error.reason) at \(error.offset)\n".utf8))
    return 2
  } catch {
    let message = (error as? Fault)?.reason == "too large" ? "too large\n" : "io error\n"
    try? writeHost(STDERR_FILENO, Array(message.utf8))
    return 1
  }
}
