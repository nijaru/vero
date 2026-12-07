@available(macOS 27.0, *)
public func countTwo<I: BorrowingIteratorProtocol & ~Copyable & ~Escapable>(
    _ it: inout I
) throws -> Int {
#if OVERLAP
    let first = try it.nextSpan(maxCount: 1)
    let second = try it.nextSpan(maxCount: 1)
    return first.count + second.count
#elseif LAST_USE
    let first = try it.nextSpan(maxCount: 1)
    let n = first.count
#else
    let n: Int
    do {
        let first = try it.nextSpan(maxCount: 1)
        n = first.count
    }
#endif
#if !OVERLAP
    let second = try it.nextSpan(maxCount: 1)
    return n + second.count
#endif
}
