package comparison

import "core:os"

Error :: enum {
	None,
	IO,
	Too_Large,
	No_Buffer,
	Too_Long,
	Truncated,
	Wrong_Length,
	Policy,
	Refused,
	No_Space,
	Downstream,
	No_Progress,
}

error_name :: proc(err: Error) -> string {
	#partial switch err {
	case .Too_Long:     return "TooLong"
	case .Truncated:    return "Truncated"
	case .Wrong_Length: return "WrongLength"
	case .Policy:       return "Policy"
	case .No_Buffer:    return "NoBuffer"
	case:              return "io error"
	}
}

Span :: struct {
	start, equals, end: int,
}

Index :: struct {
	input: []u8,
	rows:  [dynamic]Span,
}

Parse_Error :: struct {
	reason: string,
	offset: int,
}

key_byte :: proc(b: u8) -> bool {
	return b >= 'a' && b <= 'z' || b >= 'A' && b <= 'Z' ||
	       b >= '0' && b <= '9' || b == '_'
}

parse :: proc(input: []u8) -> (index: Index, err: Parse_Error) {
	index.input = input
	start, equals := 0, -1
	for b, i in input {
		if b == '\n' {
			if equals < 0 {
				err = {"missing equals", start}
				break
			}
			if _, allocation_err := append(&index.rows, Span{start, equals, i}); allocation_err != .None {
				panic("record index allocation failed")
			}
			start, equals = i + 1, -1
		} else if equals < 0 {
			if b == '=' && i > start {
				equals = i
			} else if !key_byte(b) {
				err = {"invalid byte", i}
				break
			}
		} else if b < 32 || b > 126 {
			err = {"invalid byte", i}
			break
		}
	}
	if err.reason == "" && start != len(input) {
		err = {"missing newline", len(input)}
	}
	if err.reason != "" {
		delete(index.rows)
		index.rows = nil
	}
	return
}

find_value :: proc(index: ^Index, key: string) -> ([]u8, bool) {
	for row in index.rows {
		if string(index.input[row.start:row.equals]) == key {
			return index.input[row.equals + 1:row.end], true
		}
	}
	return nil, false
}

recover :: proc(index: ^Index) -> []u8 {
	input := index.input
	delete(index.rows)
	index^ = {}
	return input
}

// Caller owns the returned allocation, even on a read/size error.
read_bounded :: proc(file: ^os.File) -> ([]u8, Error) {
	input := make([]u8, 1048576 + 1) or_else panic("input allocation failed")
	used := 0
	for used < len(input) {
		n, err := os.read(file, input[used:])
		used += n
		if err != nil && err != .EOF {
			return input[:used], .IO
		}
		if n == 0 || err == .EOF {
			break
		}
	}
	if used > 1048576 {
		return input[:used], .Too_Large
	}
	return input[:used], .None
}

// stdout is unbuffered OS I/O. A short success is retried; host errors are not
// swallowed by fmt's convenience printing API.
host_write :: proc(file: ^os.File, bytes: []u8) -> Error {
	done := 0
	for done < len(bytes) {
		n, err := os.write(file, bytes[done:])
		done += n
		if err != nil || n == 0 {
			return .IO
		}
	}
	return .None
}
