//! Test-only crate root so the voice module compiles and is tested standalone before the
//! parent registers `mod voice;` in lib.rs (declared as `[[test]] voice_engine`).
//! Once wired, this file and the `[[test]]` entry can be dropped.
#![allow(dead_code)]

#[path = "mod.rs"]
mod voice;
