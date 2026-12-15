//! Terminal interface of Arch OS: settings, answers, task runs, failure reports. The modules are
//! embedded: `product.yaml`, `lib.sh` and the module folders.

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
