//! SIGTERM, SIGHUP and SIGINT stop the work as leaving does. By default they end the program at
//! once, and a script in its own session runs on without it.

use std::sync::mpsc::Sender;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use crate::ui::Msg;

/// Sends `Msg::Stop` for each of the three signals.
pub fn forward(tx: Sender<Msg>) -> std::io::Result<()> {
    let mut signals = Signals::new([SIGTERM, SIGHUP, SIGINT])?;
    std::thread::spawn(move || {
        for _ in signals.forever() {
            if tx.send(Msg::Stop).is_err() {
                return;
            }
        }
    });
    Ok(())
}
