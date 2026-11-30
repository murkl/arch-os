//! Terminal interface for the embedded modules: settings, answers, task runs, failure reports.
//! Nothing OS-specific is compiled in. The product is `product.yaml`, `lib.sh` and the module
//! folders.

mod cli;
mod i18n;
mod log;
mod record;
mod script;
mod signals;
mod spec;
mod store;
mod term;
mod trace;
mod ui;
mod unattended;
mod version;

/// Every product file, keyed by its path relative to the product.
mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

fn main() -> std::process::ExitCode {
    cli::main()
}
