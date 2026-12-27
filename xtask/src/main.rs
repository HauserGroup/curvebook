#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

fn main() -> std::process::ExitCode {
    xtask::run_cli()
}
