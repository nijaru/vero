; Use delimiters rather than the entire declaration or expression range.
(_ "{" @start "}" @end) @indent
(_ "(" @start ")" @end) @indent
(_ "[" @start "]" @end) @indent
(closure_parameters "|" @start "|" @end) @indent
["}" ")" "]"] @outdent
