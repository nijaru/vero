#![forbid(unsafe_code)]

mod drivers;

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::process::ExitCode;

use rust_comparison::records::{self, Index, InputError};

struct Failure {
    status: u8,
    message: String,
}

impl Failure {
    fn io(_: impl std::fmt::Debug) -> Self {
        Self {
            status: 1,
            message: "io error".into(),
        }
    }
}

fn parse(bytes: Vec<u8>) -> Result<Index, Failure> {
    Index::parse(bytes).map_err(|error| Failure {
        status: 2,
        message: format!("{} at {}", error.reason, error.offset),
    })
}

fn line(output: &mut impl Write, bytes: &[u8]) -> Result<(), Failure> {
    output
        .write_all(bytes)
        .and_then(|()| output.write_all(b"\n"))
        .map_err(Failure::io)
}

fn run(args: &[OsString], output: &mut impl Write) -> Result<u8, Failure> {
    let command = args.first().and_then(|arg| arg.to_str());
    if command == Some("pipeline") && args.len() == 2 {
        let input = records::read_bounded(io::stdin().lock()).map_err(input_error)?;
        let case = args[1]
            .to_str()
            .ok_or_else(|| Failure::io("non-UTF8 case"))?;
        let json = drivers::run(case, &input).map_err(|message| Failure { status: 1, message })?;
        line(output, json.as_bytes())?;
        return Ok(0);
    }
    let valid = match command {
        Some("records" | "recover") => args.len() == 2,
        Some("query") => args.len() == 3,
        _ => false,
    };
    if !valid {
        return Err(Failure {
            status: 1,
            message: "usage: records FILE | query FILE KEY | recover FILE | pipeline CASE".into(),
        });
    }
    let bytes =
        records::read_bounded(File::open(&args[1]).map_err(Failure::io)?).map_err(input_error)?;
    let index = parse(bytes)?;
    match command {
        Some("records") => {
            line(output, index.len().to_string().as_bytes())?;
            for row in 0..index.len() {
                line(output, index.entry(row).key)?;
            }
        }
        Some("query") => match index.find(args[2].as_encoded_bytes()) {
            Some(entry) => line(output, entry.value)?,
            None => return Ok(3),
        },
        Some("recover") => {
            let entry = index.find(b"a").ok_or_else(|| Failure::io("missing a"))?;
            line(output, entry.value)?;
            let mut bytes = index.into_bytes();
            let byte = bytes
                .get_mut(2)
                .ok_or_else(|| Failure::io("short recovery input"))?;
            *byte = b'n';
            let reparsed = parse(bytes)?;
            let entry = reparsed
                .find(b"a")
                .ok_or_else(|| Failure::io("missing a"))?;
            line(output, entry.value)?;
        }
        _ => unreachable!("validated command"),
    }
    Ok(0)
}

fn input_error(error: InputError) -> Failure {
    match error {
        InputError::TooLarge => Failure {
            status: 1,
            message: "too large".into(),
        },
        InputError::Io(error) => Failure::io(error),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut output = io::stdout().lock();
    let result = run(&args, &mut output).and_then(|status| {
        output.flush().map_err(Failure::io)?;
        Ok(status)
    });
    match result {
        Ok(status) => ExitCode::from(status),
        Err(failure) => {
            eprintln!("{}", failure.message);
            ExitCode::from(failure.status)
        }
    }
}
