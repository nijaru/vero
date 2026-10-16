package comparison

import "core:fmt"
import "core:os"
import "core:sys/posix"

line :: proc(bytes: []u8) -> Error {
	if err := host_write(os.stdout, bytes); err != .None {
		return err
	}
	return host_write(os.stdout, []u8{'\n'})
}

print_value :: proc(index: ^Index, key: string) -> (bool, Error) {
	value, found := find_value(index, key)
	if !found {
		return false, .None
	}
	return true, line(value)
}

records_command :: proc(command, path, key: string) -> (int, Error) {
	file, open_err := os.open(path)
	if open_err != nil {
		return 1, .IO
	}
	defer os.close(file)
	input, read_err := read_bounded(file)
	defer delete(input)
	if read_err != .None {
		return 1, read_err
	}
	index, parse_err := parse(input)
	defer delete(index.rows)
	if parse_err.reason != "" {
		message := fmt.aprintf("%s at %d\n", parse_err.reason, parse_err.offset)
		defer delete(message)
		if err := host_write(os.stderr, transmute([]u8)message); err != .None {
			return 1, err
		}
		return 2, .None
	}
	switch command {
	case "records":
		count := fmt.aprintf("%d", len(index.rows))
		defer delete(count)
		if err := line(transmute([]u8)count); err != .None {
			return 1, err
		}
		for span in index.rows {
			if err := line(input[span.start:span.equals]); err != .None {
				return 1, err
			}
		}
	case "query":
		found, err := print_value(&index, key)
		if err != .None {
			return 1, err
		}
		if !found {
			return 3, .None
		}
	case "recover":
		found, err := print_value(&index, "a")
		if err != .None || !found || len(input) < 3 {
			return 1, .IO
		}
		owner := recover(&index)
		owner[2] = 'n'
		index, parse_err = parse(owner)
		if parse_err.reason != "" {
			return 1, .IO
		}
		_, final_err := print_value(&index, "a")
		if final_err != .None {
			return 1, final_err
		}
	}
	return 0, .None
}

run :: proc(args: []string) -> (int, Error) {
	if len(args) == 2 && args[0] == "pipeline" {
		input, err := os.read_entire_file(os.stdin, context.allocator)
		defer delete(input)
		if err != nil {
			return 1, .IO
		}
		bytes, pipeline_err := run_pipeline(args[1], input)
		defer delete(bytes)
		if pipeline_err != .None {
			return 1, pipeline_err
		}
		return 0, line(bytes)
	}
	if len(args) == 3 && args[0] == "query" {
		return records_command(args[0], args[1], args[2])
	}
	if len(args) == 2 && (args[0] == "records" || args[0] == "recover") {
		return records_command(args[0], args[1], "")
	}
	return 1, .IO
}

main :: proc() {
	posix.signal(.SIGPIPE, auto_cast posix.SIG_IGN)
	status, err := run(os.args[1:])
	if err != .None {
		message := "io error\n"
		if err == .Too_Large {
			message = "too large\n"
		}
		_ = host_write(os.stderr, transmute([]u8)message)
		status = 1
	}
	os.exit(status)
}
