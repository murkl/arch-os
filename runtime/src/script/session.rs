//! A background script: output to the log and the page, from fd 3 what it reports.

use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process_group};

use unicode_width::UnicodeWidthStr;

#[derive(Debug)]
pub enum Event {
    /// A finished line.
    Line(String),
    /// The current state of a line redrawn in place.
    Drawn(String),
    /// A task of the run begins, by its id.
    Start(String),
    /// A task of the run ended.
    End(String, Result<(), Ending>),
    /// The script itself ended, after everything else.
    Exit(Result<(), Ending>),
}

/// How a script or a task of it failed, as `Failure` reads it.
#[derive(Debug, Default)]
pub struct Ending {
    /// None where no status is known, as for a script that never started.
    pub code: Option<i32>,
    /// The trap's report. A status chosen with `exit` has none.
    pub fail: Option<String>,
    pub stderr: String,
}

impl Ending {
    /// A script that never ran, or ended without a status worth a text.
    pub fn unstarted(stderr: String) -> Ending {
        Ending {
            stderr,
            ..Ending::default()
        }
    }
}

pub struct Session {
    pid: i32,
}

/// Stderr lines a failure keeps, since a tool's real message comes last.
const KEEP: usize = 8;
/// Time a stopped script gets to end by itself, so pacman finishes its package and arch-chroot
/// unmounts.
const GRACE: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(10)
};
/// Time a killed process may take to exit. One in disk wait exits once the disk answers.
const GONE: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);
/// Time the output may take to end after its script. A process left behind keeps the pipes open
/// without an end, one that ends shortly after its script is no reason to warn.
const DRAIN: Duration = if cfg!(test) {
    Duration::from_secs(2)
} else {
    Duration::from_secs(10)
};
/// Bytes a pipe holds.
const PIPE: usize = 1 << 16;
/// Bytes of an unfinished line shown, a progress bar's end.
const SHOWN: usize = 4096;
/// Bytes of an unfinished line kept for the log, above any line a tool prints.
const LINE: usize = 1 << 20;

impl Session {
    /// `name` labels the script in the log.
    pub(super) fn spawn(
        name: String,
        mut cmd: Command,
        sink: impl Fn(Event) + Send + 'static,
    ) -> Result<Session, String> {
        let (events, events_w) =
            rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).map_err(|e| e.to_string())?;
        let raw = events_w.as_raw_fd();
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Own session: no terminal to stop on or draw into, and one group, so a stop reaches
        // everything the step started.
        // SAFETY: setsid, dup2 and fcntl are async-signal-safe.
        unsafe {
            cmd.pre_exec(move || {
                rustix::process::setsid()?;
                attach_fd3(raw)
            })
        };
        let mut child = cmd.spawn().map_err(|e| format!("bash: {e}"))?;
        drop(events_w);
        let pid = child.id() as i32;
        let out = Pipe::new(child.stdout.take().unwrap().into())?;
        let err = Pipe::new(child.stderr.take().unwrap().into())?;
        let events = Pipe::new(events)?;
        std::thread::spawn(move || {
            let mut reader = Reader {
                out,
                err,
                events,
                fail: None,
                tail: Vec::new(),
                sink,
            };
            if !reader.follow(&mut child) {
                crate::warn!("{name}: a process left behind holds the output");
            }
            let result = match child.wait() {
                Ok(s) if s.success() => Ok(()),
                Ok(s) => Err(reader.ending(s.code().or(s.signal().map(|n| 128 + n)))),
                Err(e) => Err(Ending {
                    stderr: e.to_string(),
                    ..Ending::default()
                }),
            };
            (reader.sink)(Event::Exit(result));
        });
        Ok(Session { pid })
    }

    /// Stops the script and everything it started, returns once none of it runs. TERM first, so
    /// a package transaction ends between packages. KILL after the grace period, survivors are
    /// logged.
    pub fn stop(&self) {
        let Some(group) = Pid::from_raw(self.pid) else {
            return;
        };
        for (signal, bound) in [(Signal::TERM, GRACE), (Signal::KILL, GONE)] {
            match kill_process_group(group, signal) {
                Ok(()) => {}
                Err(Errno::SRCH) => return,
                Err(e) => {
                    crate::error!("stop: {}: {e}", self.pid);
                    return;
                }
            }
            let deadline = Instant::now() + bound;
            while Instant::now() < deadline {
                if running(self.pid).is_empty() {
                    return;
                }
                std::thread::sleep(POLL);
            }
        }
        crate::error!("stop: still running: {}", running(self.pid).join(", "));
    }
}

/// Live processes of a group as pid, name and state (D is disk wait). Zombies are left out, a
/// PID 1 may never reap them.
fn running(group: i32) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let group = group.to_string();
    dir.filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("stat")).ok())
        .filter_map(|stat| {
            // pid (name) state ppid pgrp …, where the name may hold spaces and parentheses.
            let (head, rest) = stat.rsplit_once(") ")?;
            let (pid, name) = head.split_once(" (")?;
            let mut fields = rest.split(' ');
            let state = fields.next()?;
            (state != "Z" && fields.nth(1)? == group).then(|| format!("{pid} {name} {state}"))
        })
        .collect()
}

/// Puts `fd` at 3 in the child, where the trap writes its report. Runs between fork and exec.
fn attach_fd3(fd: RawFd) -> std::io::Result<()> {
    // SAFETY: fd stays open in the parent until spawn returns, and 3 is ours to replace in the child.
    unsafe {
        let source = BorrowedFd::borrow_raw(fd);
        if fd == 3 {
            rustix::io::fcntl_setfd(source, rustix::io::FdFlags::empty())?;
        } else {
            let mut three = std::mem::ManuallyDrop::new(OwnedFd::from_raw_fd(3));
            rustix::io::dup2(source, &mut three)?;
        }
    }
    Ok(())
}

/// The read end of a pipe, never waited on.
struct Pipe {
    file: std::fs::File,
    buf: Vec<u8>,
    open: bool,
}

impl Pipe {
    fn new(fd: OwnedFd) -> Result<Pipe, String> {
        rustix::io::ioctl_fionbio(&fd, true).map_err(|e| e.to_string())?;
        Ok(Pipe {
            file: fd.into(),
            buf: Vec::new(),
            open: true,
        })
    }

    /// Takes in what the pipe holds at this moment, and hands on each finished line.
    fn lines(&mut self, mut each: impl FnMut(&[u8])) {
        let mut chunk = [0u8; 8192];
        let mut taken = 0;
        while self.open && taken < PIPE {
            match self.file.read(&mut chunk) {
                Ok(0) => self.open = false,
                Ok(n) => {
                    taken += n;
                    self.buf.extend_from_slice(&chunk[..n]);
                    while let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
                        let line: Vec<u8> = self.buf.drain(..=i).collect();
                        each(&line[..line.len() - 1]);
                    }
                }
                // A signal cut the read short, not the output.
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(_) => self.open = false,
            }
        }
    }
}

/// Reads the three pipes of a script as one stream.
struct Reader<S> {
    out: Pipe,
    err: Pipe,
    events: Pipe,
    /// Of the task at work, or of the script where it has none.
    fail: Option<String>,
    tail: Vec<String>,
    sink: S,
}

impl<S: Fn(Event)> Reader<S> {
    /// Until every pipe ended. False where a process the script left behind holds one.
    fn follow(&mut self, child: &mut Child) -> bool {
        let mut deadline = None;
        loop {
            self.wait();
            self.read();
            if ![&self.out, &self.err, &self.events].iter().any(|p| p.open) {
                return true;
            }
            if deadline.is_none() && !matches!(child.try_wait(), Ok(None)) {
                deadline = Some(Instant::now() + DRAIN);
            }
            if deadline.is_some_and(|at| Instant::now() >= at) {
                // What the pipes held unfinished is the last there is.
                for pipe in [&mut self.out, &mut self.err, &mut self.events] {
                    pipe.open = false;
                }
                self.read();
                return false;
            }
        }
    }

    /// Until a pipe has something, or a moment passed.
    fn wait(&self) {
        let pipes = [&self.out, &self.err, &self.events];
        let open = pipes.iter().filter(|p| p.open);
        let mut fds: Vec<PollFd> = open.map(|p| PollFd::new(&p.file, PollFlags::IN)).collect();
        let time = Timespec {
            tv_sec: 0,
            tv_nsec: POLL.as_nanos() as _,
        };
        // An error only ends the wait early, and the reads tell what it was.
        let _ = poll(&mut fds, Some(&time));
    }

    /// The reports are read first and told last: whatever a task wrote before its end is in the
    /// other pipes by then, so it still counts as its own. Its end takes it, no start clears it,
    /// since a quick task's start and end may be read at once.
    fn read(&mut self) {
        let mut reports = Vec::new();
        self.events
            .lines(|line| reports.push(String::from_utf8_lossy(line).into_owned()));
        for (pipe, tail) in [(&mut self.out, None), (&mut self.err, Some(&mut self.tail))] {
            output(pipe, tail, &self.sink);
        }
        for report in reports {
            self.told(report);
        }
    }

    fn told(&mut self, report: String) {
        let fields: Vec<&str> = report.split('\t').collect();
        match fields[..] {
            ["start", id, title] => {
                crate::info!("{title}");
                (self.sink)(Event::Start(id.to_string()));
            }
            ["end", id, status] => {
                let id = id.to_string();
                let result = match status.parse() {
                    Ok(0) => Ok(()),
                    code => Err(self.ending(code.ok())),
                };
                (self.sink)(Event::End(id, result));
            }
            // The first one: a trap that fails itself may report again.
            ["fail", ..] => {
                self.fail.get_or_insert(report);
            }
            _ => crate::warn!("unknown report: {report}"),
        }
    }

    fn ending(&mut self, code: Option<i32>) -> Ending {
        Ending {
            code,
            fail: self.fail.take(),
            stderr: std::mem::take(&mut self.tail).join("\n"),
        }
    }
}

/// Finished lines to the log and the sink, a line redrawn in place to the sink alone, and the
/// last ones to the `tail`.
fn output(pipe: &mut Pipe, mut tail: Option<&mut Vec<String>>, sink: &impl Fn(Event)) {
    let was = pipe.buf.len();
    let mut finished = |line: &[u8]| {
        let line = drawn(line);
        if line.is_empty() {
            return;
        }
        crate::log::write("OUT", &line);
        if let Some(tail) = &mut tail {
            tail.push(line.clone());
            if tail.len() > KEEP {
                tail.remove(0);
            }
        }
        sink(Event::Line(line));
    };
    pipe.lines(&mut finished);
    if !pipe.open {
        finished(&std::mem::take(&mut pipe.buf));
        return;
    }
    // An unfinished line is a progress bar redrawing itself. Only its end is shown, the log gets
    // the line whole.
    if pipe.buf.len() > LINE {
        pipe.buf.drain(..pipe.buf.len() - LINE);
    }
    if pipe.buf.len() != was {
        let current = drawn(&pipe.buf[pipe.buf.len().saturating_sub(SHOWN)..]);
        if !current.is_empty() {
            sink(Event::Drawn(current));
        }
    }
}

/// The last redraw after `\r`, without escapes and control characters, which would corrupt the
/// frame. Tabs expand to stops of eight, as in a terminal.
fn drawn(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let last = text
        .rsplit('\r')
        .find(|s| !s.trim().is_empty())
        .unwrap_or_default();
    let mut out = String::new();
    let mut chars = last.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.peek() == Some(&'\\')) {
                            chars.next_if_eq(&'\\');
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\t' => out.extend(std::iter::repeat_n(' ', 8 - out.width() % 8)),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_color_and_keeps_the_last_redraw() {
        assert_eq!(
            drawn(b"\x1b[1;32m:: \x1b[0mSynchronizing"),
            ":: Synchronizing"
        );
        assert_eq!(drawn(b"( 1/2) 50%\r( 2/2) 100%"), "( 2/2) 100%");
        assert_eq!(drawn(b"( 1/2) 50%\r"), "( 1/2) 50%");
        assert_eq!(drawn(b"\x1b]0;title\x07done\tnow"), "done    now");
        assert_eq!(drawn(b"a\tb\tc"), "a       b       c");
        assert_eq!(
            drawn(b"one\r\r"),
            "one",
            "a line ended with \\r\\n by its program"
        );
    }
}
