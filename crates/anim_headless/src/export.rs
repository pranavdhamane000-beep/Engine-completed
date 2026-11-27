mod camera;
mod character_pack;
mod cli;
// This bin and `anim_headless` each compile their own copy of the module tree,
// so `cli.rs`'s `crate::determinism` path needs the declaration here too.
mod determinism;
use clap::Parser;

fn main() {
    match cli::Cli::parse().run() {
        Ok(()) => {}
        Err(e) => {
            eprintln!("Error: {}", e);
            std::process::exit(1);
        }
    }
}
