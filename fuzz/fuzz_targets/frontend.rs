#![no_main]

#[path = "../../tests/support/frontend.rs"]
mod frontend;

libfuzzer_sys::fuzz_target!(|text: &str| frontend::check(text));
