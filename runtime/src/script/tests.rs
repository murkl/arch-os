//! The scripts as the interface runs them and on their own: required answers against the yaml,
//! tasks, events and log, with stand-ins for the tasks.

use std::process::Output;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use super::*;
use crate::spec::{Kind, MODULES, Module, Options, module};
use crate::store::Store;

/// An empty folder of this test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// ─── A script of any kind ────────────────────────────────────────────────────

fn spawn(body: &str) -> (Session, Receiver<Event>) {
    let (tx, rx) = channel();
    let mut cmd = Command::new("bash");
    cmd.args(["-c", body]);
    let session = Session::spawn("test".into(), cmd, move |e| drop(tx.send(e))).unwrap();
    (session, rx)
}

/// Every event up to the end, one word each.
fn told(rx: Receiver<Event>) -> Vec<String> {
    let mut seen = Vec::new();
    let ended = |r: Result<(), Ending>| match r {
        Ok(()) => "ok".into(),
        Err(e) => format!("{:?} {} {:?}", e.code, e.stderr, e.fail),
    };
    loop {
        seen.push(match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Line(l) => format!("line {l}"),
            Event::Drawn(l) => format!("drawn {l}"),
            Event::Start(id) => format!("start {id}"),
            Event::End(id, r) => format!("end {id} {}", ended(r)),
            Event::Exit(r) => {
                seen.push(format!("exit {}", ended(r)));
                return seen;
            }
        });
    }
}

/// A line longer than a pipe's buffer arrives in pieces.
#[test]
fn a_long_line_arrives_whole() {
    let seen = told(spawn("printf 'start%200000s\\n' end").1);
    let line = seen.iter().find(|l| l.starts_with("line ")).unwrap();
    assert!(line.ends_with("end") && line.len() == 200_010, "{line}");
}

#[test]
fn a_script_ends_though_a_process_it_left_holds_the_output() {
    let seen = told(spawn("sleep 8 & echo done").1);
    assert_eq!(seen, ["line done", "exit ok"]);
}

#[test]
fn a_line_redrawn_in_place_is_told_from_a_finished_one() {
    let seen = told(spawn("printf '50%%'; sleep 0.3; printf '\\r100%%\\n'").1);
    assert_eq!(seen, ["drawn 50%", "line 100%", "exit ok"]);
}

/// Stderr and the trap's report belong to the task that was at work, not to the next one.
#[test]
fn what_a_task_wrote_is_told_before_its_end_and_as_its_own() {
    let body = r"
        printf 'start\ta\tA\n' >&3; echo one; echo why >&2; printf 'end\ta\t7\n' >&3
        printf 'start\tb\tB\n' >&3; echo two; printf 'fail\tb\t1\tf\t2\tfalse\t\n' >&3
        printf 'end\tb\t1\n' >&3; exit 1";
    let mut seen = told(spawn(body).1);
    // Each pipe keeps its order, two of them have none between them.
    let lines: Vec<String> = seen.extract_if(.., |l| l.starts_with("line ")).collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(
        seen,
        [
            "start a",
            "end a Some(7) why None",
            "start b",
            "end b Some(1)  Some(\"fail\\tb\\t1\\tf\\t2\\tfalse\\t\")",
            "exit Some(1)  None",
        ]
    );
}

/// A script that traps TERM cleans up and exits, one that ignores it is killed after the grace
/// period. Either way the stop returns once nothing of it runs.
#[test]
fn a_stop_asks_first_and_kills_what_stays() {
    let out = folder("stop").join("asked");
    for (trap, asked) in [
        (format!("trap 'echo >{}' TERM", out.display()), true),
        ("trap '' TERM".to_string(), false),
    ] {
        let _ = std::fs::remove_file(&out);
        let (session, rx) = spawn(&format!("{trap}\necho $$\nsleep 30 &\nwait\n"));
        let Event::Line(group) = rx.recv_timeout(Duration::from_secs(10)).unwrap() else {
            panic!("no group");
        };
        session.stop();
        // Zombies are ignored, PID 1 of a container may never reap them.
        let ps = Command::new("ps")
            .args(["-e", "-o", "pgid=,stat="])
            .output();
        let ps = String::from_utf8(ps.unwrap().stdout).unwrap();
        let left = ps.lines().filter(|l| {
            let mut fields = l.split_whitespace();
            fields.next() == Some(&group) && !fields.next().unwrap_or("Z").starts_with('Z')
        });
        assert_eq!(left.count(), 0, "{trap}");
        assert_eq!(out.exists(), asked, "{trap}");
    }
    std::fs::remove_dir_all(out.parent().unwrap()).unwrap();
}

#[test]
fn a_start_removes_what_a_run_no_longer_running_left() {
    let base = folder("base");
    let program = env!("CARGO_PKG_NAME");
    let mut gone = Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    let left = base.join(format!("{program}-{}", gone.id()));
    let running = base.join(format!("{program}-1"));
    let other = base.join(format!("other-{}", gone.id()));
    for d in [&left, &running, &other] {
        std::fs::create_dir_all(d.join("sub")).unwrap();
    }
    let own = create(&base).unwrap();
    assert!(!left.exists(), "a dead run's folder stays");
    assert!(running.exists() && other.exists() && own.exists());
    std::fs::remove_dir_all(&base).unwrap();
}

// ─── The modules ────────────────────────────────────────────────────────────

const SCRIPT: &str = "installer/installer.sh";

fn installer() -> &'static Module {
    module("installer").unwrap()
}

/// Bash with `script`, the module's script at `file` as `$1` and `dir` as `$2`.
fn by_hand(script: &str, file: &Path, dir: &Path) -> Output {
    let mut cmd = Command::new("bash");
    cmd.args(["-c", script, "--"]).arg(file).arg(dir);
    cmd.current_dir(dir).output().unwrap()
}

/// Valid answers under a profile, every switch on for `None`.
fn answered(profile: Option<usize>, dir: &Path) -> Store {
    let mut store = Store::new(installer(), dir, false);
    store.language = "en".into();
    store.apply(&installer().presets[profile.unwrap_or(0)]);
    for s in &installer().settings {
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
fn the_required_answers_are_those_of_the_yaml() {
    const ASK: &str = r#"
        source "$1"
        for dir in "$2"/*/; do
            MODULE_CONF="${dir}installer.conf"
            (load_answers && check_answers) 2>"${dir}lacks"
        done"#;
    let root = folder("answers");
    let mut cases = Vec::new();
    for profile in [None, Some(0), Some(1)] {
        for s in installer().settings.iter().filter(|s| !s.kind.secret()) {
            let mut values = match (&s.options, s.kind) {
                (Options::Listed(listed), _) => listed.clone(),
                (_, Kind::Bool) => [spec::TRUE, spec::FALSE].map(String::from).to_vec(),
                _ => Vec::new(),
            };
            values.push(String::new());
            for value in values {
                let dir = root.join(format!("{:04}", cases.len()));
                let mut store = answered(profile, &dir);
                store.set(&s.name, &value);
                store.save().unwrap();
                cases.push((format!("{profile:?} {}={value}", s.name), dir, store));
            }
        }
    }
    let out = by_hand(ASK, &path(SCRIPT).unwrap(), &root);
    assert!(out.stderr.is_empty(), "{}", said(&out));
    for (case, dir, store) in &cases {
        let mut missing: Vec<&str> = store.missing().iter().map(|s| s.name.as_str()).collect();
        missing.sort();
        let lacks = std::fs::read_to_string(dir.join("lacks")).unwrap();
        let mut named: Vec<&str> = lacks.split_whitespace().skip(2).collect();
        named.sort();
        assert_eq!(named, missing, "{case}: {lacks}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// A task without a file fails mid-run, a file without a task never runs.
#[test]
fn every_task_has_its_file() {
    for module in MODULES {
        let script = module_script(module);
        let mut named: Vec<String> = (titles(&script).iter())
            .map(|t| format!("{}.sh", t.id))
            .collect();
        named.sort();
        let files = std::fs::read_dir(path(&format!("{module}/tasks")).unwrap()).unwrap();
        let mut files: Vec<String> = files
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        assert_eq!(named, files);
    }
}

fn module_script(id: &str) -> String {
    let script = module(id).unwrap().script();
    std::fs::read_to_string(path(&script).unwrap()).unwrap()
}

#[test]
fn every_plan_has_its_titles() {
    open(installer());
    let known = titles(&module_script("installer"));
    let dir = folder("plan");
    for profile in [None, Some(0), Some(1)] {
        let store = answered(profile, &dir);
        store.save().unwrap();
        let plan = plan(&store.env()).unwrap();
        assert!(plan.len() > 10, "{profile:?}: {plan:?}");
        for task in plan {
            assert!(known.contains(&task), "{task:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A repair does what was asked before it, and the answer file holds none of that.
#[test]
fn a_repair_goes_by_what_was_asked_before_it() {
    let dir = folder("repair");
    for (snapshot, boot, tasks) in [
        ("none", spec::FALSE, &["system"][..]),
        ("none", spec::TRUE, &["system", "boot"]),
        (
            "@snapshots/2/snapshot",
            spec::FALSE,
            &["system", "snapshot"],
        ),
        (
            "@snapshots/2/snapshot",
            spec::TRUE,
            &["system", "snapshot", "boot"],
        ),
    ] {
        let mut store = Store::new(module("recovery").unwrap(), &dir, false);
        store.set("ARCH_OS_RECOVERY_DISK", "/dev/vda");
        let open: Vec<&str> = store.open().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            open,
            [
                "ARCH_OS_RECOVERY_PASSWORD",
                "ARCH_OS_RECOVERY_SNAPSHOT",
                "ARCH_OS_RECOVERY_BOOT"
            ]
        );
        store.set("ARCH_OS_RECOVERY_SNAPSHOT", snapshot);
        store.set("ARCH_OS_RECOVERY_BOOT", boot);
        store.save().unwrap();
        let file = std::fs::read_to_string(dir.join("recovery.conf")).unwrap();
        assert!(
            !file.contains("SNAPSHOT") && !file.contains("BOOT"),
            "{file}"
        );
        let mut cmd = Command::new("bash");
        cmd.arg(path("recovery/recovery.sh").unwrap()).arg("--plan");
        let plan = planned(cmd.envs(store.env()).output().unwrap()).unwrap();
        let ids: Vec<&str> = plan.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, tasks, "{snapshot} {boot}");
        store.forget();
        assert_eq!(store.open().len(), 3);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A question that finds no system tells it by its status, and its list stays with the script.
#[test]
fn a_disk_without_a_system_refuses_the_snapshots() {
    let run = "source \"$1\"; close_target() { echo closed; }; target_partition() { :; }; \
               ARCH_OS_RECOVERY_DISK=/dev/vda options_snapshots";
    let out = by_hand(run, &path("recovery/recovery.sh").unwrap(), Path::new("/"));
    assert_eq!(out.status.code(), Some(6), "{}", said(&out));
    assert!(module("recovery").unwrap().errors.contains_key(&6));
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "none\n");
}

/// A copy of the Installer with answers of the Core profile, where each task but `own` says its
/// name.
fn product(name: &str, own: &[(&str, &str)]) -> PathBuf {
    let dir = folder(name).join("installer");
    std::fs::create_dir_all(dir.join("tasks")).unwrap();
    lib(&dir);
    let script = module_script("installer");
    for task in titles(&script) {
        let own = own.iter().find(|(id, _)| *id == task.id);
        let body = own.map_or("echo \"ran ${TASK}\"\n", |(_, body)| body);
        std::fs::write(dir.join("tasks").join(format!("{}.sh", task.id)), body).unwrap();
    }
    std::fs::write(dir.join("installer.sh"), script).unwrap();
    answered(Some(1), &dir).save().unwrap();
    dir
}

/// lib.sh where a script in `dir` sources it.
fn lib(dir: &Path) {
    let to = dir.with_file_name("runtime");
    std::fs::create_dir(&to).unwrap();
    std::fs::copy(path("runtime/lib.sh").unwrap(), to.join("lib.sh")).unwrap();
}

/// The run on a machine that passes every check.
const RUN: &str = "source \"$1\"; check_machine() { :; }; on_virtual_machine() { false; }; ";

#[test]
fn a_run_passes_a_failed_optional_task_and_ends_at_any_other() {
    let own = [
        ("shell", "echo why >&2\nexit 7\n"),
        ("orphans", "true\nfalse\n"),
        ("snapper", "unmount_target() { false; }\n\nunmount_target\n"),
    ];
    let dir = product("run", &own);
    let run = format!("{RUN}ARCH_OS_PASSWORD=x main 3>\"$2/events\"");
    let out = by_hand(&run, &dir.join("installer.sh"), &dir);
    let events = std::fs::read_to_string(dir.join("events")).unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    let tail = format!(
        "start\tshell\tSet up the shell enhancement\nend\tshell\t7\n\
         start\torphans\tRemove orphaned packages\n\
         fail\torphans\t1\t{0}/orphans.sh\t2\tfalse\t\nend\torphans\t1\n\
         start\tsnapper\tSet up snapshots\n\
         fail\tsnapper\t1\t{0}/snapper.sh\t1\tfalse\t\nend\tsnapper\t1\n",
        dir.join("tasks").display()
    );
    assert!(events.ends_with(&tail), "{events}");
    let ran = String::from_utf8(out.stdout).unwrap();
    assert!(ran.contains("ran user\n") && !ran.contains("ran copy-config"));
    assert!(
        !dir.join("installer.log").exists(),
        "the runtime keeps the log"
    );
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// Without the runtime, the log holds output and events, and the end names what failed.
#[test]
fn a_run_by_hand_keeps_its_own_log() {
    let dir = product("hand", &[("editor", "exit 7\n")]);
    let run = format!("{RUN}ARCH_OS_PASSWORD=x main 3>&-");
    let out = by_hand(&run, &dir.join("installer.sh"), &dir);
    assert!(out.status.success(), "{}", said(&out));
    let log = std::fs::read_to_string(dir.join("installer.log")).unwrap();
    assert!(log.contains("end\teditor\t7\n") && log.contains("ran copy-config\n"));
    let end = "Failed optional task: Set up the text editor\nArch OS installed\n";
    assert!(log.ends_with(end), "{log}");
    assert!(String::from_utf8(out.stdout).unwrap().ends_with(&log));
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// Before the first task: no password to be had, one in the answer file, an unknown argument.
#[test]
fn a_run_that_cannot_finish_never_starts() {
    let dir = product("refused", &[]);
    let password = "echo \"ARCH_OS_PASSWORD='x'\" >>\"$2/installer.conf\"; ";
    for (before, args, status, why) in [
        ("", "", 1, "ARCH_OS_PASSWORD not set"),
        ("", "--dry-run", 64, "usage:"),
        (password, "", 1, "holds a password"),
    ] {
        let run = format!("{before}{RUN}main {args} 3>&- </dev/null");
        let out = by_hand(&run, &dir.join("installer.sh"), &dir);
        let (ran, stderr) = (out.stdout, String::from_utf8(out.stderr).unwrap());
        assert_eq!(out.status.code(), Some(status), "{stderr}");
        assert!(stderr.contains(why), "{stderr}");
        assert!(!String::from_utf8(ran).unwrap().contains("ran "));
    }
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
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
        let out = by_hand(run, &dir.join("installer.sh"), &dir);
        let events = std::fs::read_to_string(dir.join("events")).unwrap();
        let file = dir.join("tasks/user.sh");
        let fail = told.map_or(String::new(), |(line, command)| {
            format!(
                "fail\tuser\t{status}\t{}\t{line}\t{command}\t\n",
                file.display()
            )
        });
        assert_eq!(events, fail, "{body}");
        assert_eq!(out.status.code(), Some(status), "{body}");
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}

/// An action names its function: a failing command and a failing last line alike.
#[test]
fn a_failed_action_names_its_function_and_line() {
    let script = module_script("installer");
    let (body, start) = script.rsplit_once("\n# Run, not sourced.").unwrap();
    let helpers = "broken() {\n    false\n}\nundecided() {\n    [ a = b ] && echo never\n}\n\
                   outer() {\n    broken\n}\nchosen() {\n    exit 12\n}";
    let dir = folder("action").join("installer");
    std::fs::create_dir(&dir).unwrap();
    lib(&dir);
    let file = dir.join("installer.sh");
    std::fs::write(
        &file,
        format!("{body}\n{helpers}\n# Run, not sourced.{start}"),
    )
    .unwrap();
    let first = body.matches('\n').count() + 1;
    for (function, line, command, named) in [
        ("broken", 2, "false", "broken"),
        ("undecided", 5, "[ a = b ]", "undecided"),
        ("outer", 2, "false", "broken"),
        ("chosen", 0, "", ""),
    ] {
        let mut cmd = Command::new("bash");
        cmd.args(["-c", ACT, "--"]).arg(&file).arg(function);
        let (tx, rx) = channel();
        let sink = move |e| drop(tx.send(e));
        let _session = Session::spawn("test".into(), cmd, sink).unwrap();
        let Event::Exit(Err(ending)) = rx.recv_timeout(Duration::from_secs(10)).unwrap() else {
            panic!("{function} succeeds");
        };
        let f = Failure::new("X", SCRIPT, ending);
        if function == "chosen" {
            assert!(f.deliberate && f.code == 12 && f.line == 0, "{f:?}");
            continue;
        }
        assert_eq!(
            (f.line as usize, f.command.as_str(), f.function.as_str()),
            (first + line, command, named),
            "{f:?}"
        );
        assert!(!f.deliberate && f.code == 1, "{f:?}");
    }
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// DRY_RUN comes from the run, never from the caller's environment.
#[test]
fn a_script_sees_only_the_runs_own_flag() {
    open(installer());
    let flag = |env: &[(String, String)]| {
        let cmd = bash(&["--plan"], env).unwrap();
        let mut set = cmd.get_envs().filter(|(k, _)| *k == spec::DRY_RUN);
        set.next().and_then(|(_, v)| v.map(|v| v.to_owned()))
    };
    assert_eq!(flag(&[]), None);
    let dry = [(spec::DRY_RUN.to_string(), spec::TRUE.to_string())];
    assert_eq!(flag(&dry), Some(spec::TRUE.into()));
}

/// What the gate shows, and the status that tells it to offer a network.
#[test]
fn a_refused_machine_says_why() {
    let checks = "on_arch_live_image() { :; }; is_root() { :; }; booted_in_uefi() { :; }; ";
    for (answers, status, why) in [
        ("secure_boot_off() { false; }", 1, "Secure Boot enabled."),
        (
            "secure_boot_off() { :; }; check_online() { false; }",
            spec::OFFLINE,
            "No internet connection.",
        ),
    ] {
        let run = format!("source \"$1\"; {checks}{answers}; {}", spec::MACHINE);
        let out = by_hand(&run, &path(SCRIPT).unwrap(), Path::new("/"));
        assert_eq!(out.status.code(), Some(status));
        assert!(said(&out).starts_with(why), "{}", said(&out));
    }
}
