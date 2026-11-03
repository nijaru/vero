// The argument at the call site is Copyable, but this declaration admits
// noncopyable T too. Its body has no proof permitting a second owning use.
func unprovedFanout<T: ~Copyable>(_ item: consuming T, _ cache: Bounded<T>) -> T {
  _ = cache.insert(copy item)
  return consume item
}

func copyableArgumentDoesNotRecheckBody() {
  let cache = Bounded<UInt8>(limit: 1)
  _ = unprovedFanout(7, cache)
}
