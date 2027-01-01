//! installer.sh run on its own: its plan and required answers against installer.yaml, its events
//! and its log, with stand-ins for the tasks.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::spec::{self, Kind, Module, Options};
use crate::store::Store;

const SCRIPT: &str = "installer/installer.sh";

fn module() -> &'static Module {
    spec::loaded().module("installer").unwrap()
}

/// An empty folder of this test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn bash(script: &str, file: &Path, dir: &Path) -> Output {
    let mut cmd = Command::new("bash");
    cmd.args(["-c", script, "--"]).arg(file).arg(dir);
    cmd.current_dir(dir).output().unwrap()
}

/// Valid answers under a profile, every switch on for `None`.
fn answered(profile: Option<usize>, dir: &Path) -> Store {
    let mut store = Store::new(module(), dir, false);
    store.language = "en".into();
    store.apply(&module().presets[profile.unwrap_or(0)]);
    for s in &module().settings {
        if s.kind == Kind::Bool && profile.is_none() {
            store.set(&s.name, spec::TRUE);
        }
    }
    for (name, value) in [
        ("ARCH_OS_USERNAME", "tux"),
        ("ARCH_OS_LOCALE_LANG", "de_DE"),
        ("ARCH_OS_VCONSOLE_KEYMAP", "de-latin1"),
        ("ARCH_OS_TIMEZONE", "Europe/Berlin"),
        ("ARCH_OS_DISK", "/dev/vda"),
        ("ARCH_OS_SSH_KEY", "ssh-ed25519 AAAA"),
    ] {
        store.set(name, value);
    }
    store
}

/// Each answer changed to each of its values and to none, from every profile.
#[test]
fn the_plan_and_the_required_answers_are_those_of_the_yaml() {
    const ASK: &str = r#"
        source "$1"
        value_virtual_machine() { echo "$VM"; }
        for dir in "$2"/*/; do
            MODULE_CONF="${dir}installer.conf"
            (load_answers && DRY_RUN=true tasks) >"${dir}plan"
            (load_answers && check_answers) 2>"${dir}lacks"
        done"#;
    let root = folder("plan");
    let bools = [spec::TRUE, spec::FALSE].map(String::from);
    let mut cases = Vec::new();
    for profile in [None, Some(0), Some(1)] {
        for s in module().settings.iter().filter(|s| !s.kind.secret()) {
            let mut values = match (&s.options, s.kind) {
                (Options::Listed(listed), _) => listed.clone(),
                (_, Kind::Bool) => bools.to_vec(),
                _ => Vec::new(),
            };
            values.push(String::new());
            for value in values {
                let dir = root.join(format!("{:04}", cases.len()));
                let mut store = answered(profile, &dir);
                store.set(&s.name, &value);
                let vm = bools[cases.len() % 2].clone();
                store.set("ARCH_OS_VIRTUAL_MACHINE", &vm);
                store.save().unwrap();
                let conf = std::fs::read_to_string(store.path()).unwrap();
                std::fs::write(store.path(), format!("{conf}VM={vm}\n")).unwrap();
                cases.push((
                    format!("{profile:?} {}={value} VM={vm}", s.name),
                    dir,
                    store,
                ));
            }
        }
    }
    let out = bash(ASK, &super::path(SCRIPT).unwrap(), &root);
    assert!(out.stderr.is_empty(), "{}", super::said(&out));
    for (case, dir, store) in &cases {
        let read = |name| std::fs::read_to_string(dir.join(name)).unwrap();
        let mut missing: Vec<&str> = store.missing().iter().map(|s| s.name.as_str()).collect();
        missing.sort();
        let lacks = read("lacks");
        let mut named: Vec<&str> = lacks.split_whitespace().skip(2).collect();
        named.sort();
        assert_eq!(named, missing, "{case}: {lacks}");
        // Nothing runs on answers that lack one.
        if !missing.is_empty() {
            continue;
        }
        let tasks = (module().tasks.iter()).filter(|t| store.applies(&t.when));
        let plan: String = tasks
            .map(|t| {
                let kind = if t.allow_failure { "optional" } else { "task" };
                format!("{kind}\t{}\t{}\n", t.id, t.title)
            })
            .collect();
        assert_eq!(read("plan"), plan, "{case}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// A copy of the script with answers of the Core profile, where each task but `own` says its name.
fn product(name: &str, own: &[(&str, &str)]) -> PathBuf {
    let dir = folder(name);
    std::fs::create_dir(dir.join("tasks")).unwrap();
    std::fs::copy(super::path(SCRIPT).unwrap(), dir.join("installer.sh")).unwrap();
    for task in &module().tasks {
        let own = own.iter().find(|(id, _)| *id == task.id);
        let body = own.map_or("echo \"ran ${TASK}\"\n", |(_, body)| body);
        std::fs::write(dir.join("tasks").join(format!("{}.sh", task.id)), body).unwrap();
    }
    answered(Some(1), &dir).save().unwrap();
    dir
}

/// The run on a machine that passes every check.
const RUN: &str =
    "source \"$1\"; check_machine() { :; }; value_virtual_machine() { echo false; }; ";

#[test]
fn a_run_passes_a_failed_optional_task_and_ends_at_any_other() {
    let own = [
        ("editor", "echo why >&2\nexit 7\n"),
        ("orphans", "true\nfalse\n"),
        ("snapper", "unmount_target() { false; }\n\nunmount_target\n"),
    ];
    let dir = product("run", &own);
    let script = dir.join("installer.sh");
    let run = format!("{RUN}ARCH_OS_PASSWORD=x main 3>\"$2/events\"");
    let out = bash(&run, &script, &dir);
    let events = std::fs::read_to_string(dir.join("events")).unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", super::said(&out));
    let tasks = dir.join("tasks");
    let tail = format!(
        "start\teditor\tSet up the text editor\nend\teditor\t7\n\
         start\torphans\tRemove orphaned packages\n\
         fail\torphans\t1\t{0}/orphans.sh\t2\tfalse\nend\torphans\t1\n\
         start\tsnapper\tSet up snapshots\n\
         fail\tsnapper\t1\t{0}/snapper.sh\t1\tfalse\nend\tsnapper\t1\n",
        tasks.display()
    );
    assert!(events.ends_with(&tail), "{events}");
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("ran user\n") && !said.contains("ran copy-config"));
    assert!(
        !dir.join("installer.log").exists(),
        "the runtime keeps the log"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Without the runtime, the log holds output and events, and the end names what failed.
#[test]
fn a_run_by_hand_keeps_its_own_log() {
    let dir = product("hand", &[("editor", "exit 7\n")]);
    let run = format!("{RUN}ARCH_OS_PASSWORD=x main 3>&-");
    let out = bash(&run, &dir.join("installer.sh"), &dir);
    assert!(out.status.success(), "{}", super::said(&out));
    let log = std::fs::read_to_string(dir.join("installer.log")).unwrap();
    assert!(log.contains("end\teditor\t7\n") && log.contains("ran copy-config\n"));
    let end = "Failed optional task: Set up the text editor\nArch OS installed\n";
    assert!(log.ends_with(end), "{log}");
    assert!(String::from_utf8(out.stdout).unwrap().ends_with(&log));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Before the first task: no password to be had, one in the answer file, an unknown argument.
#[test]
fn a_run_that_cannot_finish_never_starts() {
    let dir = product("refused", &[]);
    let script = dir.join("installer.sh");
    let password = "echo \"ARCH_OS_PASSWORD='x'\" >>\"$2/installer.conf\"; ";
    for (before, args, status, why) in [
        ("", "", 1, "ARCH_OS_PASSWORD not set"),
        ("", "--dry-run", 64, "usage:"),
        (password, "", 1, "holds a password"),
    ] {
        let run = format!("{before}{RUN}main {args} 3>&- </dev/null");
        let out = bash(&run, &script, &dir);
        let (said, stderr) = (out.stdout, String::from_utf8(out.stderr).unwrap());
        assert_eq!(out.status.code(), Some(status), "{stderr}");
        assert!(stderr.contains(why), "{stderr}");
        assert!(!String::from_utf8(said).unwrap().contains("ran "));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Status, line and command of a failed task, nothing for a status it chose itself.
#[test]
fn a_failed_task_names_its_own_line() {
    for (body, status, told) in [
        ("echo one\nfalse\necho two\n", 1, Some((2, "false"))),
        // In a helper: the line that called it.
        (
            "true\ndry_run\n",
            1,
            Some((2, "[ \"$DRY_RUN\" = \"true\" ]")),
        ),
        ("f() {\n    false\n}\nf\n", 1, Some((2, "false"))),
        // A last line that fails without a failed command.
        ("true\n[ a = b ] && echo never\n", 1, Some((2, "[ a = b ]"))),
        ("return 5\n", 5, Some((1, "return 5"))),
        // Within a substitution the enclosing command decides.
        ("x=$(false)\necho never\n", 1, Some((1, "x=$(false)"))),
        ("echo \"$(false)\"\nexit 7\n", 7, None),
        (
            "false <<EOF\nline\nEOF\n",
            1,
            Some((1, "false <<EOF line EOF ")),
        ),
        ("true\nif then\n", 2, Some((1, "true"))),
    ] {
        let dir = product("task", &[("user", body)]);
        let run = "bash \"$1\" --task user 3>\"$2/events\"";
        let out = bash(run, &dir.join("installer.sh"), &dir);
        let events = std::fs::read_to_string(dir.join("events")).unwrap();
        let file = dir.join("tasks/user.sh");
        let fail = told.map_or(String::new(), |(line, command)| {
            format!(
                "fail\tuser\t{status}\t{}\t{line}\t{command}\n",
                file.display()
            )
        });
        assert_eq!(events, fail, "{body}");
        assert_eq!(out.status.code(), Some(status), "{body}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
