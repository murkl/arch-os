//! The only place that starts processes. All work is the open module's script, given the answers
//! as variables and read back as exit status, stdout and the events it reports.
//!
//! The embedded product is written out once per process, readable by this user only.

mod handover;
mod session;

pub use session::{Ending, Event, Session};

use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::i18n::t;
use crate::spec::{self, Shell};

static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();

/// Product path of the open module's script.
static SCRIPT: OnceLock<String> = OnceLock::new();

/// Opens the one module of this process.
pub fn open(module: &spec::Module) {
    SCRIPT.get_or_init(|| module.script());
}

/// The product on disk: `$XDG_RUNTIME_DIR/<program>-<pid>`, or under the temp dir.
pub fn dir() -> Result<&'static Path, String> {
    DIR.get_or_init(|| {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        create(&base)
    })
    .as_ref()
    .map(PathBuf::as_path)
    .map_err(Clone::clone)
}

fn create(base: &Path) -> Result<PathBuf, String> {
    sweep(base);
    let dir = base.join(format!("{}-{}", env!("CARGO_PKG_NAME"), std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, bytes) in crate::embedded::FILES {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(dir)
}

/// Removes the folders of dead runs. A run ended by a signal leaves its folder, so does every
/// test run, which never reaches `cleanup`.
fn sweep(base: &Path) {
    let prefix = concat!(env!("CARGO_PKG_NAME"), "-");
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.strip_prefix(prefix))
            .and_then(|n| n.parse().ok())
            .and_then(rustix::process::Pid::from_raw)
        else {
            continue;
        };
        let dead = rustix::process::test_kill_process(pid) == Err(rustix::io::Errno::SRCH);
        if dead && entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

pub fn cleanup() {
    if let Some(Ok(dir)) = DIR.get() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Path of a product file on disk.
fn path(rel: &str) -> Result<PathBuf, String> {
    Ok(dir()?.join(rel))
}

/// Calls a function of the script, sourced first. A non-zero status is an answer.
const CALL: &str = "source \"$1\" && \"$2\"";

/// Calls it as a task of its own, which reports where it failed.
const ACT: &str = "source \"$1\" && process_action \"$2\"";

/// Bash with the script, or `-c` and what to do with it, and the answers.
fn bash(args: &[&str], env: &[(String, String)]) -> Result<Command, String> {
    let script = path(SCRIPT.get().ok_or("no module is open")?)?;
    let mut cmd = Command::new("bash");
    if let [wrapper, rest @ ..] = args
        && !wrapper.starts_with("--")
    {
        cmd.args(["-c", wrapper, "--"]).arg(script);
        cmd.args(rest);
    } else {
        cmd.arg(script).args(args);
    }
    // Set by the runtime alone, so an inherited value never reaches a real run.
    cmd.env_remove(spec::DRY_RUN);
    cmd.envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    Ok(cmd)
}

/// Waits for a script beside the interface, in a session of its own: no terminal to stop on, read
/// or draw into.
fn output(mut cmd: Command) -> Result<std::process::Output, String> {
    // SAFETY: setsid is async-signal-safe.
    unsafe { cmd.pre_exec(|| rustix::process::setsid().map(drop).map_err(Into::into)) };
    cmd.output().map_err(|e| format!("bash: {e}"))
}

/// The last stderr lines of a script, or its status.
fn said(out: &std::process::Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return match out.status.code() {
            Some(c) => format!("exit {c}"),
            None => "stopped by a signal".into(),
        };
    }
    lines[lines.len().saturating_sub(8)..].join("\n")
}

/// Runs a function and returns its stdout, end trimmed, or how it ended.
fn answer(shell: &Shell, env: &[(String, String)]) -> Result<String, Ending> {
    let out = bash(&[CALL, &shell.0], env).and_then(output);
    let out = out.map_err(Ending::unstarted)?;
    if !out.status.success() {
        return Err(Ending {
            code: out.status.code(),
            ..Ending::unstarted(said(&out))
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

pub fn run(shell: &Shell, env: &[(String, String)]) -> Result<String, String> {
    answer(shell, env).map_err(|ending| ending.stderr)
}

/// Function output per line, blank lines dropped. Only line ends are trimmed: a leading tab
/// follows an empty value, which is an answer too.
pub fn lines(shell: &Shell, env: &[(String, String)]) -> Result<Vec<String>, Ending> {
    Ok(answer(shell, env)?
        .lines()
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.trim().is_empty())
        .collect())
}

/// Why this machine takes no run, as its status and the last line the check wrote.
pub fn refused(env: &[(String, String)]) -> Option<(i32, String)> {
    let out = match bash(&[CALL, spec::MACHINE], env).and_then(output) {
        Ok(out) if out.status.success() => return None,
        Ok(out) => out,
        Err(e) => return Some((1, e)),
    };
    let why = said(&out).lines().last().unwrap_or_default().to_string();
    Some((out.status.code().unwrap_or(1), why))
}

/// A task of the run, as the script names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub title: String,
    /// The run goes past its failure.
    pub optional: bool,
}

/// The tasks these answers lead to, in order.
pub fn plan(env: &[(String, String)]) -> Result<Vec<Task>, String> {
    planned(output(bash(&["--plan"], env)?)?)
}

fn planned(out: std::process::Output) -> Result<Vec<Task>, String> {
    if !out.status.success() {
        return Err(said(&out));
    }
    let plan = String::from_utf8_lossy(&out.stdout);
    let task = |line: &str| match line.split('\t').collect::<Vec<_>>()[..] {
        [kind, id, title] => Ok(Task {
            id: id.into(),
            title: title.into(),
            optional: kind == "optional",
        }),
        _ => Err(format!("{line:?} is not a task")),
    };
    plan.lines().map(task).collect()
}

/// Every task the script may run, read from its text: `task <id> "<title>"`.
pub fn titles(script: &str) -> Vec<Task> {
    let task = |line: &str| {
        let (kind, rest) = line.trim_start().split_once(' ')?;
        let (id, title) = rest.split_once(" \"")?;
        matches!(kind, "task" | "optional").then(|| Task {
            id: id.into(),
            title: title.trim_end().trim_end_matches('"').into(),
            optional: kind == "optional",
        })
    };
    script.lines().filter_map(task).collect()
}

/// Starts the whole run in the background, its output to the log and the events to `sink`.
pub fn work(
    env: &[(String, String)],
    sink: impl Fn(Event) + Send + 'static,
) -> Result<Session, String> {
    Session::spawn("run".into(), bash(&[], env)?, sink)
}

/// Starts a function as an action, like the run.
pub fn act(
    shell: &Shell,
    env: &[(String, String)],
    sink: impl Fn(Event) + Send + 'static,
) -> Result<Session, String> {
    Session::spawn(shell.0.clone(), bash(&[ACT, &shell.0], env)?, sink)
}

/// Runs a function on the terminal in place of the interface and waits for it. Nothing is
/// captured or logged.
pub fn handover(shell: &Shell, env: &[(String, String)]) -> Result<(), Ending> {
    let cmd = bash(&[CALL, &shell.0], env).map_err(Ending::unstarted)?;
    match handover::run(cmd) {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(Ending {
            code: status.code(),
            ..Ending::default()
        }),
        Err(e) => Err(Ending::unstarted(e)),
    }
}

/// A failed script: task or action, file and line, command and stderr.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Failure {
    /// Title of the task or action, empty for the run itself.
    pub unit: String,
    pub action: bool,
    pub script: String,
    pub line: u32,
    /// The function of `line`, for an action.
    pub function: String,
    pub code: i32,
    pub command: String,
    pub stderr: String,
    /// Ended by `exit`, not a failed command, so the status is chosen and may have a text.
    pub deliberate: bool,
    /// Size of the log when it failed, where the log page opens.
    pub logged: Option<u64>,
}

impl Failure {
    /// Of `unit`, whose own lines are in the product file `script`.
    pub fn new(unit: &str, script: &str, ending: Ending) -> Failure {
        let mut f = Failure {
            unit: unit.to_string(),
            script: script.to_string(),
            code: ending.code.unwrap_or(1),
            deliberate: ending.code.is_some(),
            stderr: ending.stderr,
            logged: crate::log::size(),
            ..Failure::default()
        };
        // As `process_report` in runtime/lib.sh writes it.
        let fail = ending.fail.unwrap_or_default();
        if let ["fail", _, code, file, line, command, function] =
            fail.split('\t').collect::<Vec<_>>()[..]
        {
            f.code = code.parse().unwrap_or(f.code);
            f.script = short(file);
            f.line = line.parse().unwrap_or(0);
            f.command = command.to_string();
            f.function = function.to_string();
            f.deliberate = false;
        }
        f
    }

    /// Label and value rows of a failure report. Short wins over exact.
    pub fn fields(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut add = |label: String, value: &str| {
            if !value.is_empty() {
                out.push((label, value.to_string()));
            }
        };
        add(
            if self.action { t("Action") } else { t("Task") },
            &self.unit,
        );
        if !self.script.is_empty() {
            let where_ = if self.line > 0 {
                format!("{}:{}", self.script, self.line)
            } else {
                self.script.clone()
            };
            add(t("Script"), &where_);
        }
        add(t("Function"), &self.function);
        add(t("Command"), &self.command);
        if self.code != 0 {
            add(t("Exit code"), &self.code.to_string());
        }
        out
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} failed", self.unit)?;
        for (label, value) in self.fields() {
            write!(f, "\n{label:<11} {value}")?;
        }
        if !self.stderr.is_empty() {
            write!(f, "\n{:<11} {}", "Error", self.stderr)?;
        }
        Ok(())
    }
}

/// A script path relative to the product, as its author knows it. lib.sh is sourced by way of the
/// module's folder.
fn short(p: &str) -> String {
    let relative = || {
        let path = Path::new(p).canonicalize().ok()?;
        let dir = dir().ok()?.canonicalize().ok()?;
        Some(path.strip_prefix(dir).ok()?.display().to_string())
    };
    relative().unwrap_or_else(|| p.to_string())
}

#[cfg(test)]
mod tests;
