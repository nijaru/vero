module host

import std/core/bytes

extern import
  c file "host-inline.c"

// Raw bounded descriptor I/O only. All grammar, pipeline and JSON code is Koka.
pub extern read-raw(path: string, stdin: bool): io result<bytes,string>
  c inline "comparison_read(#1,#2,kk_context())"
pub extern output(text: string, stderr: bool): io bool
  c inline "comparison_output(#1,#2,kk_context())"
pub extern setup(): io ()
  c inline "comparison_setup(kk_context())"
pub extern exit-with(code: int): io ()
  c inline "comparison_exit(#1,kk_context())"
