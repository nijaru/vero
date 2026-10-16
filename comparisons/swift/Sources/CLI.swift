#if canImport(Darwin)
  import Darwin
#else
  import Glibc
#endif

@main
struct CLI {
  static func main() { exit(runCLI(CommandLine.arguments)) }
}
