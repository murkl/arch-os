//! Terminal interface of Arch OS: settings, answers, task runs, failure reports. The modules,
//! `lib.sh` and `po/` are embedded.

mod cli;
mod i18n;
mod log;
mod script;
mod signals;
mod spec;
mod store;
mod term;
mod ui;
mod version;

/// Every product file, keyed by its path relative to the product.
mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

fn main() -> std::process::ExitCode {
    cli::main()
}
