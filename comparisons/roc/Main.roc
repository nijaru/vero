app [run!] { pf: platform "platform/main.roc" }
import pf.Host
import Records
import Pipeline

arg! = |n| {
	size = Host.arg_len!(n)
	var $bytes = []
	for i in 0..<size {
		$bytes = $bytes.append(Host.arg_byte!(n, i))
	}
	$bytes
}

output! = |fd, bytes| {
	for byte in bytes {
		if Host.write!(fd, byte) == 0 {
			return False
		}
	}
	True
}

line! = |fd, bytes| {
	if !output!(fd, bytes) {
		return False
	}
	Host.write!(fd, 10) != 0
}

io_error! = |_| {
	_ = output!(2, "io error\n".to_utf8())
	1
}

read! = |fd| {
	var $bytes = []
	while $bytes.len() <= 1048576 {
		value = Host.read!(fd)
		if value == -1 {
			return Ok($bytes)
		}
		if value < 0 {
			return Err("io error\n")
		}
		$bytes = $bytes.append(value.to_u8_wrap())
	}
	Err("too large\n")
}

run! = |_| {
	command = Str.from_utf8_lossy(arg!(1))
	fd = if command == "pipeline" 0 else Host.open!(2)
	if fd < 0 {
		return io_error!({})
	}
	input = read!(fd)
	if fd != 0 {
		_ = Host.close!(fd)
	}
	data = match input {
		Ok(read_bytes) => read_bytes
		Err(message) => {
			_ = output!(2, message.to_utf8())
			return 1
		}
	}
	if command == "pipeline" {
		text = match Pipeline.run!(Str.from_utf8_lossy(arg!(2)), data) {
			Ok(json) => json
			Err(Io) => return io_error!({})
		}
		if !output!(1, "${text}\n".to_utf8()) {
			return io_error!({})
		}
		return 0
	}
	index = match Records.parse(data) {
		Ok(parsed) => parsed
		Err(error) => {
			_ = output!(2, "${error.reason} at ${error.offset.to_str()}\n".to_utf8())
			return 2
		}
	}
	if command == "records" {
		if !output!(1, "${index.rows.len().to_str()}\n".to_utf8()) {
			return io_error!({})
		}
		for row in index.rows {
			if !line!(1, Records.bytes(index, row, True)) {
				return io_error!({})
			}
		}
		return 0
	}
	key = if command == "recover" "a".to_utf8() else arg!(3)
	found = match Records.find(index, key) {
		Ok(value) => value
		Err(Missing) => return 3
	}
	if !line!(1, found) {
		return io_error!({})
	}
	if command == "recover" {
		recovered = Records.recover(index)
		changed = match recovered.set(2, 110) {
			Ok(bytes) => bytes
			Err(OutOfBounds) => crash "a parsed entry must contain at least three bytes"
		}
		next = match Records.parse(changed) {
			Ok(parsed) => parsed
			Err(error) => {
				_ = output!(2, "${error.reason} at ${error.offset.to_str()}\n".to_utf8())
				return 2
			}
		}
		value = match Records.find(next, "a".to_utf8()) {
			Ok(bytes) => bytes
			Err(Missing) => return 3
		}
		if !line!(1, value) {
			return io_error!({})
		}
	}
	0
}
