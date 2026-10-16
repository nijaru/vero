#include "share/atspre_staload.hats"
staload "host.sats"
staload _ = "prelude/DATS/array.dats"
staload _ = "prelude/DATS/arrayptr.dats"
#include "source.hats"
implement main0 () = let
  val resource = Buffer(arrayptr_make_elt<uchar>(i2sz(4), int2uchar0(0)))
  val+ ~Buffer(actual) = resource
  val () = arrayptr_free(actual)
  // The actual allocation has already been consumed, not a syntax-only failure.
in arrayptr_free(actual) end
