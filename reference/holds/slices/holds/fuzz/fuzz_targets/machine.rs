#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| csf_kit::fuzz::one::<holds_app::Holds>(data));
