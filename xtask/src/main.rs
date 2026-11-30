//! ```text
//! cargo xtask repro
//! cargo xtask programs
//! ```
//!
//! - `cases.rs`: the thirteen cases and the harness that runs each on a bare `Processor`
//! - `programs.rs`: the cases' programs, generated from `asm/*.s`
//! - `assemble.rs`: assembles `asm/*.s` with `llvm-mc` into `programs.rs`

mod assemble;
mod cases;
mod programs;

use std::process::ExitCode;

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  repro     run the thirteen cases on zmu_cortex_m 72feb753 and print, for each, what the Arm
            architecture requires and what zmu does
  programs  assemble xtask/asm/*.s with llvm-mc into xtask/src/programs.rs

exit code: 0 every case behaves as Arm (repro) or the programs were written (programs),
1 a case differs from Arm, 2 the tool itself failed";

const EXIT_TOOL_ERROR: u8 = 2;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("repro") => cases::run(),
        Some("programs") => match assemble::write_programs() {
            Ok(count) => {
                println!("wrote {count} programs to xtask/src/programs.rs");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("xtask programs: {error:#}");
                ExitCode::from(EXIT_TOOL_ERROR)
            }
        },
        Some("-h" | "--help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(EXIT_TOOL_ERROR)
        }
    }
}
