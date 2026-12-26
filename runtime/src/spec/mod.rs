//! The declarations of the modules, read once. Nothing outside this module knows the yaml.
//!
//! `lib.sh` lies beside the modules, each a `<name>.yaml` with a `<name>/tasks/<task>.sh` per
//! task.

mod condition;
pub mod text;

pub use condition::When;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use regex_lite::Regex;
use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use text::Text;

pub const LIB: &str = "lib.sh";
const MODULE: &str = ".yaml";

/// The variables the runtime sets.
pub const DRY_RUN: &str = "DRY_RUN";
pub const CONF: &str = "MODULE_CONF";
pub const LOG: &str = "MODULE_LOG";
pub const LANGUAGE: &str = "MODULE_LANGUAGE";
pub const VERSION: &str = "MODULE_VERSION";

/// Bool answers, written to the answer file and compared by scripts verbatim.
pub const TRUE: &str = "true";
pub const FALSE: &str = "false";
/// The answer that picks nothing, shown like an empty one.
pub const NONE: &str = "none";

/// The lib.sh function behind the header's status.
const ONLINE: &str = "check_online";
/// The actions offered on leaving and after a successful run.
pub const LEAVE: [&str; 2] = ["restart", "shutdown"];
pub const SUCCESS: [&str; 1] = ["chroot"];

// ─── The model ───────────────────────────────────────────────────────────────

/// A lib.sh function, the only shell the yaml names, or a task script by its product path.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub enum Shell {
    Call(String),
    File(String),
}

impl TryFrom<String> for Shell {
    type Error = String;

    fn try_from(expr: String) -> Result<Shell, String> {
        match expr.strip_suffix("()").filter(|n| is_name(n)) {
            Some(name) => Ok(Shell::Call(name.to_string())),
            None => Err(format!("{expr:?} is not written name()")),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    /// The name of its yaml: command line argument and name of the answer file and log.
    #[serde(skip)]
    pub id: String,
    pub title: Text,
    /// Title of the dashboard row that starts the run.
    pub start: Text,
    /// Asked after the passwords, before the run: the question, then the consequence.
    pub confirm: Option<Text>,
    /// Shown after a finished run, the headline first.
    pub report: Option<Text>,
    /// Actions that must succeed before the run. The first failure blocks it with a page.
    #[serde(default)]
    pub requires: Vec<String>,
    pub dashboard: Vec<Entry>,
    /// Text per exit status of any of its scripts, the headline first.
    #[serde(default)]
    pub errors: BTreeMap<i32, Text>,
    #[serde(default)]
    pub presets: Vec<Preset>,
    /// Under their group in the yaml, which is their dashboard heading.
    #[serde(default, deserialize_with = "settings")]
    pub settings: Vec<Setting>,
    /// Values read off the machine instead of asked: read on open and on every answer change,
    /// never shown or stored.
    #[serde(default)]
    pub derived: BTreeMap<String, Shell>,
    /// In run order, which is file order.
    #[serde(default, deserialize_with = "tasks")]
    pub tasks: Vec<Task>,
    /// Its own and the product's.
    #[serde(default)]
    pub actions: BTreeMap<String, Action>,
}

/// A dashboard row: built in, or an action by name.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(from = "String")]
pub enum Entry {
    Start,
    Settings,
    Reset,
    Action(String),
}

impl From<String> for Entry {
    fn from(name: String) -> Entry {
        match name.as_str() {
            "start" => Entry::Start,
            "settings" => Entry::Settings,
            "reset" => Entry::Reset,
            _ => Entry::Action(name),
        }
    }
}

/// Offered on a first run: a set of answers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub title: Text,
    pub description: Text,
    pub values: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Text,
    Bool,
    List,
    OpenList,
    Password,
    NewPassword,
}

impl Kind {
    /// Never stored: asked right before the run that needs it, then forgotten.
    pub fn secret(self) -> bool {
        matches!(self, Kind::Password | Kind::NewPassword)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    #[default]
    Collapsed,
    Open,
}

/// The answers of a list: written out, or printed by a function.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(untagged)]
pub enum Options {
    #[default]
    None,
    From(Shell),
    Listed(Vec<String>),
}

/// A setting and the rules for a valid answer. The rules hold for typed and hand-edited answers
/// alike.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub title: Text,
    #[serde(default)]
    pub description: Text,
    /// Dashboard heading.
    #[serde(skip)]
    pub group: Text,
    /// An empty answer is one.
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub default: String,
    #[serde(default)]
    pub options: Options,
    /// Prints a suggestion. Still asked.
    pub prefill: Option<Shell>,
    /// Applies the answer to this machine as it is given, such as a keymap.
    pub apply: Option<Shell>,
    /// Verifies a password before it is accepted.
    pub check: Option<Shell>,
    /// Asked before anything else, with the filter open, since no keymap is set yet.
    #[serde(default)]
    pub first: bool,
    #[serde(default)]
    filter: Filter,
    #[serde(default, deserialize_with = "pattern")]
    pub pattern: Option<Regex>,
    /// Message for an invalid answer.
    pub error: Option<Text>,
    #[serde(default)]
    pub when: When,
}

impl PartialEq for Setting {
    fn eq(&self, other: &Setting) -> bool {
        self.name == other.name
    }
}

impl Setting {
    /// A setting asked first opens with the filter, no keymap is set to type `/` on.
    pub fn filter(&self) -> Filter {
        if self.first {
            Filter::Open
        } else {
            self.filter
        }
    }

    pub fn matches(&self, value: &str) -> bool {
        self.pattern.as_ref().is_none_or(|re| re.is_match(value))
    }

    fn shells(&self) -> impl Iterator<Item = &Shell> {
        let from = match &self.options {
            Options::From(shell) => Some(shell),
            _ => None,
        };
        let set = [&self.prefill, &self.apply, &self.check];
        set.into_iter().flatten().chain(from)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Task {
    /// Key under `tasks`, referenced by `yes-after`.
    #[serde(skip)]
    pub id: String,
    /// `tasks/<id>.sh` of its module.
    #[serde(skip, default = "no_script")]
    pub script: Shell,
    pub title: Text,
    #[serde(default)]
    pub when: When,
    /// A setting asked mid-run, for a value known only after earlier work, never stored. An
    /// empty list skips the task.
    pub asks: Option<Setting>,
    /// A yes or no before it runs, opening on No. No skips it.
    pub confirm: Option<Text>,
    /// Earlier tasks. If one ran in this run, `confirm` opens on Yes.
    #[serde(default)]
    pub yes_after: Vec<String>,
    #[serde(default)]
    pub allow_failure: bool,
    #[serde(default)]
    pub errors: BTreeMap<i32, Text>,
    /// Variables its scripts get in the interface language, for text the task
    /// writes into the system.
    #[serde(default)]
    pub texts: BTreeMap<String, Text>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Action {
    #[serde(skip)]
    pub id: String,
    /// A lib.sh function, exit 0 is success.
    pub run: Shell,
    pub title: Text,
    /// Text under its row. Choosing the row is the consent, so it states what leaves the
    /// machine.
    #[serde(default)]
    pub description: Text,
    /// Dashboard heading.
    pub group: Option<Text>,
    /// Shown on failure: as the page that blocks the run, or as the headline.
    pub error: Option<Text>,
    /// lib.sh functions that must succeed for this one to be offered.
    #[serde(default)]
    pub requires: Vec<Shell>,
    /// Opened on failure: the first one this machine offers.
    #[serde(default)]
    pub on_failure: Vec<String>,
    /// Asked before it runs, a page each, kept for this session only.
    #[serde(default)]
    pub inputs: Vec<Setting>,
    pub confirm: Option<Text>,
    pub report: Option<Text>,
    /// Runs in the terminal instead of a page.
    #[serde(default)]
    pub tty: bool,
    #[serde(default)]
    pub errors: BTreeMap<i32, Text>,
}

impl Module {
    pub fn setting(&self, name: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| s.name == name)
    }

    pub fn named(&self, names: &[impl AsRef<str>]) -> Vec<&Action> {
        let named = names.iter().filter_map(|n| self.actions.get(n.as_ref()));
        named.collect()
    }

    /// Every condition holds, and so do those of each setting it names: a condition on a question
    /// that is not asked never holds.
    pub fn holds(&self, when: &When, get: &impl Fn(&str) -> String) -> bool {
        when.0.iter().all(|c| {
            let asked = self.setting(&c.name);
            c.holds(get) && asked.is_none_or(|s| self.holds(&s.when, get))
        })
    }

    /// Every question: settings, action inputs, task questions.
    pub fn questions(&self) -> impl Iterator<Item = &Setting> {
        (self.settings.iter())
            .chain(self.actions.values().flat_map(|a| &a.inputs))
            .chain(self.tasks.iter().filter_map(|t| t.asks.as_ref()))
    }

    /// Every variable a script may get: the questions' and the derived values.
    pub fn declared(&self) -> impl Iterator<Item = &str> {
        (self.questions().map(|s| s.name.as_str())).chain(self.derived.keys().map(String::as_str))
    }

    /// Texts filled from the answers.
    fn filled(&self) -> impl Iterator<Item = &Text> {
        let tasks = (self.tasks.iter()).flat_map(|t| t.confirm.iter().chain(t.errors.values()));
        let actions = self.actions.values().flat_map(|a| {
            let said = [&a.error, &a.confirm, &a.report];
            said.into_iter().flatten().chain(a.errors.values())
        });
        (self.confirm.iter().chain(&self.report))
            .chain(self.errors.values())
            .chain(tasks)
            .chain(actions)
    }

    /// Every text of this module: what a catalog translates.
    #[cfg(test)]
    fn texts(&self) -> impl Iterator<Item = &Text> {
        let presets = self.presets.iter().flat_map(|p| [&p.title, &p.description]);
        let questions = self.questions().flat_map(|s| {
            [&s.title, &s.description, &s.group]
                .into_iter()
                .chain(&s.error)
        });
        let tasks =
            (self.tasks.iter()).flat_map(|t| [&t.title].into_iter().chain(t.texts.values()));
        let actions = (self.actions.values())
            .flat_map(|a| [&a.title, &a.description].into_iter().chain(&a.group));
        ([&self.title, &self.start].into_iter().chain(self.filled()))
            .chain(presets)
            .chain(questions)
            .chain(tasks)
            .chain(actions)
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub modules: Vec<Module>,
    /// The header's status check.
    pub online: Shell,
}

impl Loaded {
    pub fn module(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.id == id)
    }

    #[cfg(test)]
    pub fn texts(&self) -> impl Iterator<Item = String> {
        let texts = self.modules.iter().flat_map(Module::texts);
        texts.filter(|t| !t.is_empty()).map(|t| t.to_string())
    }
}

/// The embedded product, loaded once. The tests fail on a product that does not load, so the
/// panic never ships.
pub fn loaded() -> &'static Loaded {
    static LOADED: OnceLock<Loaded> = OnceLock::new();
    LOADED.get_or_init(|| load(crate::embedded::FILES).unwrap_or_else(|e| panic!("{e}")))
}

// ─── Reading ─────────────────────────────────────────────────────────────────

/// A map in written order, which orders the settings and the tasks.
fn ordered<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Vec<(String, T)>, D::Error> {
    struct Visit<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Visit<T> {
        type Value = Vec<(String, T)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            std::iter::from_fn(|| map.next_entry().transpose()).collect()
        }
    }
    d.deserialize_map(Visit(std::marker::PhantomData))
}

fn settings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Setting>, D::Error> {
    let groups: Vec<(String, Vec<Setting>)> = ordered(d)?;
    let settings = groups.into_iter().flat_map(|(name, mut group)| {
        (group.iter_mut()).for_each(|s| s.group = Text::from(name.clone()));
        group
    });
    Ok(settings.collect())
}

fn tasks<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Task>, D::Error> {
    let tasks: Vec<(String, Task)> = ordered(d)?;
    Ok(tasks.into_iter().map(|(id, t)| Task { id, ..t }).collect())
}

fn pattern<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Regex>, D::Error> {
    let pattern = String::deserialize(d)?;
    Regex::new(&pattern).map(Some).map_err(D::Error::custom)
}

fn no_script() -> Shell {
    Shell::File(String::new())
}

type Files<'a> = [(&'a str, &'a [u8])];

fn read<'a>(files: &Files<'a>, path: &str) -> Result<&'a str, String> {
    let found = files.iter().find(|(f, _)| *f == path);
    let (_, bytes) = found.ok_or_else(|| format!("{path}: no such file"))?;
    std::str::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8"))
}

fn yaml<'a, T: Deserialize<'a>>(files: &Files<'a>, path: &str) -> Result<T, String> {
    serde_saphyr::from_str(read(files, path)?).map_err(|e| format!("{path}: {e}"))
}

pub fn load(files: &Files) -> Result<Loaded, String> {
    let functions = functions(read(files, LIB)?);
    let mut modules = Vec::new();
    for (path, _) in files {
        let Some(id) = path.strip_suffix(MODULE).filter(|id| !id.contains('/')) else {
            continue;
        };
        let mut module: Module = yaml(files, path)?;
        module.id = id.to_string();
        for (id, action) in &mut module.actions {
            action.id = id.clone();
        }
        for task in &mut module.tasks {
            let script = format!("{id}/tasks/{}.sh", task.id);
            read(files, &script)?;
            task.script = Shell::File(script);
        }
        check(&module, &functions).map_err(|e| format!("{path}: {e}"))?;
        modules.push(module);
    }
    // Tasks without their yaml are a module that never opens.
    for (path, _) in files {
        match path.split_once("/tasks/") {
            Some((id, _)) if !id.contains('/') => read(files, &format!("{id}{MODULE}"))?,
            _ => continue,
        };
    }
    Ok(Loaded {
        modules,
        online: Shell::Call(ONLINE.to_string()),
    })
}

/// Refuses what would only fail mid-run: a function missing in lib.sh, a condition or a text on
/// an unknown variable and a named action that does not exist.
fn check(module: &Module, functions: &BTreeSet<String>) -> Result<(), String> {
    let online = Shell::Call(ONLINE.to_string());
    let actions = (module.actions.values()).flat_map(|a| a.requires.iter().chain([&a.run]));
    let mut shells = (module.questions().flat_map(Setting::shells))
        .chain(module.derived.values())
        .chain(actions)
        .chain([&online]);
    let missing = shells.find_map(|shell| match shell {
        Shell::Call(name) if !functions.contains(name) => Some(name),
        _ => None,
    });
    if let Some(name) = missing {
        return Err(format!("{name}() is not a function in {LIB}"));
    }
    let names: BTreeSet<&str> = module.declared().collect();
    let mut conditions = (module.questions().map(|s| &s.when))
        .chain(module.tasks.iter().map(|t| &t.when))
        .flat_map(|when| &when.0);
    if let Some(c) = conditions.find(|c| !names.contains(c.name.as_str())) {
        return Err(format!("when: no such variable: {}", c.name));
    }
    // A placeholder shows its value on screen and in the log.
    let secret = |name: &str| (module.questions()).any(|s| s.name == name && s.kind.secret());
    let mut shown = module.filled().flat_map(|t| text::names(t));
    if let Some(name) = shown.find(|n| !names.contains(n.as_str()) || secret(n)) {
        return Err(format!(
            "{{{{{name}}}}} is not a variable of this module, or a password"
        ));
    }
    let rows = module.dashboard.iter().filter_map(|e| match e {
        Entry::Action(name) => Some(name.as_str()),
        _ => None,
    });
    let mut named = (module.requires.iter())
        .chain(module.actions.values().flat_map(|a| &a.on_failure))
        .map(String::as_str)
        .chain(rows)
        .chain(LEAVE)
        .chain(SUCCESS);
    match named.find(|name| !module.actions.contains_key(*name)) {
        Some(name) => Err(format!("no such action: {name}")),
        None => Ok(()),
    }
}

/// Functions lib.sh defines, parsed, not run.
fn functions(lib: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in lib.lines() {
        let line = line.trim_start();
        let name = match line.strip_prefix("function ") {
            Some(rest) => rest.split(['(', ' ', '\t']).next().unwrap_or_default(),
            None => match line.split_once("()") {
                Some((name, _)) => name.trim_end(),
                None => continue,
            },
        };
        if is_name(name) {
            out.insert(name.to_string());
        }
    }
    out
}

fn is_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB_SH: (&str, &[u8]) = (LIB, b"check_online() {\n    true\n}\n");
    const SCRIPT: (&str, &[u8]) = ("one/tasks/work.sh", b"");
    const BARE: &str = "title: One
start: Start
dashboard: [start]
actions:
  restart: {run: check_online(), title: Restart}
  shutdown: {run: check_online(), title: Shut down}
  chroot: {run: check_online(), title: Shell}
";

    /// Every module found, with its task scripts.
    fn found(files: &Files) -> Result<Vec<(String, Vec<Shell>)>, String> {
        let scripts = |m: Module| m.tasks.into_iter().map(|t| t.script).collect();
        let modules = load(files)?.modules.into_iter();
        Ok(modules.map(|m| (m.id.clone(), scripts(m))).collect())
    }

    #[test]
    fn a_module_is_a_yaml_beside_lib_sh_with_its_tasks_in_the_folder_of_its_name() {
        let working = format!("{BARE}tasks:\n  work:\n    title: Work\n");
        let (bare, yaml) = (BARE.as_bytes(), working.as_bytes());
        let (bare, yaml) = (("one.yaml", bare), ("one.yaml", yaml));
        let nested: (&str, &[u8]) = ("one/data/two.yaml", b"");
        let module = |scripts: &[&str]| {
            let scripts = scripts.iter().map(|s| Shell::File(s.to_string()));
            Ok(vec![("one".to_string(), scripts.collect())])
        };
        for (files, expected) in [
            (&[LIB_SH, yaml, SCRIPT, nested][..], module(&[SCRIPT.0])),
            (&[LIB_SH, bare], module(&[])),
            (&[LIB_SH, yaml], Err(format!("{}: no such file", SCRIPT.0))),
            (&[LIB_SH, SCRIPT], Err("one.yaml: no such file".into())),
        ] {
            assert_eq!(found(files), expected);
        }
    }
}
