Records := [].{

	key_byte = |b| (b >= 97 and b <= 122) or (b >= 65 and b <= 90) or (b >= 48 and b <= 57) or b == 95

	parse : List(U8) -> Try({ input : List(U8), rows : List({ start : U64, equals : U64, end : U64 }) }, { reason : Str, offset : U64 })
	parse = |input| {
		var $rows = []
		var $start = 0
		var $equals = 0
		var $in_value = False
		var $i = 0
		for b in input {
			if b == 10 {
				if !$in_value {
					return Err({ reason: "missing equals", offset: $start })
				}
				$rows = $rows.append({ start: $start, equals: $equals, end: $i })
				$start = $i + 1
				$in_value = False
			} else if !$in_value {
				if b == 61 and $i > $start {
					$equals = $i
					$in_value = True
				} else if !key_byte(b) {
					return Err({ reason: "invalid byte", offset: $i })
				}
			} else if b < 32 or b > 126 {
				return Err({ reason: "invalid byte", offset: $i })
			}
			$i = $i + 1
		}
		if $start != input.len() {
			return Err({ reason: "missing newline", offset: input.len() })
		}
		Ok({ input, rows: $rows })
	}

	bytes = |index, row, key| if key {
		index.input.sublist({ start: row.start, len: row.equals - row.start })
	} else {
		index.input.sublist({ start: row.equals + 1, len: row.end - row.equals - 1 })
	}

	find = |index, key| {
		for row in index.rows {
			if bytes(index, row, True) == key {
				return Ok(bytes(index, row, False))
			}
		}
		Err(Missing)
	}

	# Offset index recovery discards metadata; List.set may reuse unique storage.
	# Persistence is a language property, not an exclusive-borrow guarantee.
	recover = |index| index.input

}

expect Records.parse("bad-\n".to_utf8()) == Err({ reason: "invalid byte", offset: 3 })
expect Records.parse("k=\u(0000)".to_utf8()) == Err({ reason: "invalid byte", offset: 2 })
expect Records.find(Records.parse("x=first\nx=second\n".to_utf8()).ok_or({ input: [], rows: [] }), "x".to_utf8()) == Ok("first".to_utf8())
