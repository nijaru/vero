Source := [].{
	at = |bytes, index| match bytes.get(index) {
		Ok(byte) => byte
		Err(OutOfBounds) => crash "invalid source byte index"
	}
	put = |bytes, index, byte| match bytes.set(index, byte) {
		Ok(changed) => changed
		Err(OutOfBounds) => crash "invalid source byte index"
	}
	create = |input| { input, cursor: 0, scratch: [0.U8, 0.U8, 0.U8, 0.U8], live: False, checkouts: 0.U64, returns: 0.U64, frames: 0.U64 }

	checkout = |source| {
		if source.live {
			crash "checkout while frame is live"
		}
		{ ..source, live: True, checkouts: source.checkouts + 1 }
	}
	release = |source, item| {
		if !source.live or item.token != source.checkouts {
			crash "invalid frame return"
		}
		{ ..source, live: False, returns: source.returns + 1 }
	}
	# Selected frames are lease tokens plus length, not payload lists. Access to
	# their bytes requires the explicit current source. No list clone conceals
	# the release protocol; persistence remains different from mutable lending.
	next = |source| {
		if source.live {
			crash "advance while frame is live"
		}
		if source.cursor == source.input.len() {
			return (source, Ok(End))
		}
		checked = checkout(source)
		length = at(checked.input, checked.cursor).to_u64()
		advanced = { ..checked, cursor: checked.cursor + 1 }
		item = { token: checked.checkouts, len: length }
		if length > 4 {
			return (release(advanced, item), Err("TooLong"))
		}
		if length > advanced.input.len() - advanced.cursor {
			return (release(advanced, item), Err("Truncated"))
		}
		var $scratch = advanced.scratch
		var $i = 0
		for byte in advanced.input.sublist({ start: advanced.cursor, len: length }) {
			$scratch = put($scratch, $i, byte)
			$i = $i + 1
		}
		({ ..advanced, cursor: advanced.cursor + length, scratch: $scratch, frames: advanced.frames + 1 }, Ok(Item(item)))
	}
	decode = |source, item| {
		if !source.live or source.checkouts != item.token {
			crash "use after release"
		}
		if item.len != 2 {
			return Err("WrongLength")
		}
		Ok({ kind: at(source.scratch, 0), value: at(source.scratch, 1), len: item.len })
	}
	selected = |source, predicate| {
		var $source = source
		while True {
			(next_source, result) = next($source)
			$source = next_source
			match result {
				Err(error) => return ($source, Err(error))
				Ok(End) => return ($source, Ok(End))
				Ok(Item(item)) => {
					record = match decode($source, item) {
						Ok(decoded) => decoded
						Err(error) => return (release($source, item), Err(error))
					}
					if predicate(record) {
						return ($source, Ok(Item(item)))
					}
					$source = release($source, item)
				}
			}
		}
	}
}
