#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

use std::process::ExitCode;

fn main() -> ExitCode {
    curvebook_interop_corpus::run_cli()
}
