//! `curvebook-search-loader <staged-site-dir> <out-dir>`
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [site, out] = args.as_slice() else {
        eprintln!("usage: curvebook-search-loader <staged-site-dir> <out-dir>");
        return ExitCode::from(2);
    };
    match curvebook_search_loader::run(&PathBuf::from(site), &PathBuf::from(out)) {
        Ok(o) => {
            println!("loader: {} sections from {} pages and {} A–Z entries", o.sections.len(), o.pages, o.az_entries);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("loader: {e}");
            ExitCode::FAILURE
        }
    }
}
