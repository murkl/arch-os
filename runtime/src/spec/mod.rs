//! The declarations of the modules, read once. Nothing outside this module knows the yaml.
//!
//! `product.yaml` and `lib.sh` lie beside the modules, each a folder with a `module.yaml` and a
//! `tasks/<task>/` folder per task.

pub mod condition;
pub mod text;

pub use condition::Condition;

use regex_lite::Regex;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub const PRODUCT: &str = "product.yaml";
pub const LIB: &str = "lib.sh";
pub const MODULE: &str = "module.yaml";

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
const ONLINE: &str = "check_online()";
/// The actions offered on leaving and after a successful run.
pub const LEAVE: [&str; 2] = ["restart", "shutdown"];
pub const SUCCESS: [&str; 1] = ["chroot"];

// ─── The model ───────────────────────────────────────────────────────────────

/// A lib.sh function, the only shell the yaml names, or a task script by its product path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shell {
    Call(String),
    File(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    /// The folder name: command line argument and name of the answer file and log.
    pub id: String,
    pub title: String,
    /// Title of the dashboard row that starts the run.
    pub start: String,
    /// Asked after the passwords, before the run: the question, then the consequence.
    pub confirm: Option<String>,
    /// Shown after a finished run, the headline first.
    pub report: Option<String>,
    /// Actions that must succeed before the run. The first failure blocks it with a page.
    pub requires: Vec<String>,
    pub dashboard: Vec<Entry>,
    /// Text per exit status of any of its scripts, the headline first.
    pub errors: BTreeMap<i32, String>,
    pub presets: Vec<Preset>,
    pub settings: Vec<Setting>,
    pub derived: Vec<Derived>,
    /// In run order, which is file order.
    pub tasks: Vec<Task>,
    pub actions: Vec<Action>,
}

/// A dashboard row: built in, or an action by name.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Start,
    Settings,
    Reset,
    Action(String),
}

/// Offered on a first run: a set of answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub title: String,
    pub description: String,
    pub values: BTreeMap<String, String>,
}

/// A value read off the machine instead of asked: read on open and on every answer change, never
/// shown or stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Derived {
    pub name: String,
    pub from: Shell,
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

/// A setting and the rules for a valid answer. The rules hold for typed and hand-edited answers
/// alike.
#[derive(Clone, Debug)]
pub struct Setting {
    pub name: String,
    pub kind: Kind,
    pub title: String,
    pub description: String,
    /// Dashboard heading.
    pub group: String,
    /// An empty answer is one.
    pub optional: bool,
    pub default: String,
    /// The answers of a list: written out, or printed by `options_from`.
    pub options: Vec<String>,
    pub options_from: Option<Shell>,
    /// Prints a suggestion. Still asked.
    pub prefill: Option<Shell>,
    /// Applies the answer to this machine as it is given, such as a keymap.
    pub apply: Option<Shell>,
    /// Verifies a password before it is accepted.
    pub check: Option<Shell>,
    /// Asked before anything else, with the filter open, since no keymap is set yet.
    pub first: bool,
    pub filter: Filter,
    pub pattern: Option<Regex>,
    /// Message for an invalid answer.
    pub error: Option<String>,
    pub when: Vec<Condition>,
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    /// Key under `tasks`, referenced by `yes-after`.
    pub id: String,
    /// Its folder in the product: `installer/tasks/partition`.
    pub dir: String,
    pub title: String,
    pub when: Vec<Condition>,
    /// A setting asked mid-run, for a value known only after earlier work, never stored. An
    /// empty list skips the task.
    pub asks: Option<Setting>,
    /// A yes or no before it runs, opening on No. No skips it.
    pub confirm: Option<String>,
    /// Earlier tasks. If one ran in this run, `confirm` opens on Yes.
    pub yes_after: Vec<String>,
    pub allow_failure: bool,
    pub errors: BTreeMap<i32, String>,
    /// Variables its scripts get in the interface language, for text the task
    /// writes into the system.
    pub texts: BTreeMap<String, String>,
}

impl Task {
    pub fn script(&self) -> Shell {
        Shell::File(format!("{}/task.sh", self.dir))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub id: String,
    /// A lib.sh function, exit 0 is success.
    pub run: Shell,
    pub title: String,
    /// Text under its row. Choosing the row is the consent, so it states what leaves the
    /// machine.
    pub description: String,
    /// Dashboard heading.
    pub group: Option<String>,
    /// Shown on failure: as the page that blocks the run, or as the headline.
    pub error: Option<String>,
    /// lib.sh functions that must succeed for this one to be offered.
    pub requires: Vec<Shell>,
    /// Opened on failure: the first one this machine offers.
    pub on_failure: Vec<String>,
    /// Asked before it runs, a page each, kept for this session only.
    pub inputs: Vec<Setting>,
    pub confirm: Option<String>,
    pub report: Option<String>,
    /// Runs in the terminal instead of a page.
    pub tty: bool,
    pub errors: BTreeMap<i32, String>,
}

impl Module {
    pub fn setting(&self, name: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| s.name == name)
    }

    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.id == id)
    }

    pub fn named(&self, names: &[impl AsRef<str>]) -> Vec<&Action> {
        names
            .iter()
            .filter_map(|n| self.action(n.as_ref()))
            .collect()
    }

    /// Every condition holds, and so do those of each setting it names: a condition on a question
    /// that is not asked never holds.
    pub fn holds(&self, when: &[Condition], get: &impl Fn(&str) -> String) -> bool {
        when.iter().all(|c| {
            c.holds(get)
                && self
                    .setting(&c.name)
                    .is_none_or(|s| self.holds(&s.when, get))
        })
    }

    /// Every variable a script may get: settings, derived values, action inputs, task questions.
    pub fn declared(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.settings.iter().map(|s| s.name.as_str()).collect();
        out.extend(self.derived.iter().map(|d| d.name.as_str()));
        for a in &self.actions {
            out.extend(a.inputs.iter().map(|s| s.name.as_str()));
        }
        out.extend(
            self.tasks
                .iter()
                .filter_map(|t| t.asks.as_ref())
                .map(|a| a.name.as_str()),
        );
        out
    }

    /// Text for exit status `code`: the unit's own, else the module's.
    pub fn told<'a>(&'a self, own: &'a BTreeMap<i32, String>, code: i32) -> Option<&'a str> {
        own.get(&code)
            .or_else(|| self.errors.get(&code))
            .map(String::as_str)
    }

    /// Every text of this module once, in order: what a catalog translates.
    #[cfg(test)]
    pub fn texts(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |s: &str| {
            if !s.is_empty() && !out.iter().any(|o| o == s) {
                out.push(s.to_string());
            }
        };
        add(&self.title);
        add(&self.start);
        add(self.confirm.as_deref().unwrap_or_default());
        add(self.report.as_deref().unwrap_or_default());
        for p in &self.presets {
            add(&p.title);
            add(&p.description);
        }
        let setting = |add: &mut dyn FnMut(&str), s: &Setting| {
            add(&s.title);
            add(&s.description);
            add(&s.group);
            add(s.error.as_deref().unwrap_or_default());
        };
        for s in &self.settings {
            setting(&mut add, s);
        }
        self.errors.values().for_each(|e| add(e));
        for t in &self.tasks {
            add(&t.title);
            if let Some(a) = &t.asks {
                setting(&mut add, a);
            }
            add(t.confirm.as_deref().unwrap_or_default());
            t.errors.values().for_each(|e| add(e));
            t.texts.values().for_each(|e| add(e));
        }
        for a in &self.actions {
            add(&a.title);
            add(&a.description);
            add(a.group.as_deref().unwrap_or_default());
            add(a.error.as_deref().unwrap_or_default());
            add(a.confirm.as_deref().unwrap_or_default());
            add(a.report.as_deref().unwrap_or_default());
            a.errors.values().for_each(|e| add(e));
            for s in &a.inputs {
                setting(&mut add, s);
            }
        }
        out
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
    pub fn texts(&self) -> Vec<String> {
        self.modules.iter().flat_map(Module::texts).collect()
    }
}

/// The embedded product, loaded once. The tests fail on a product that does not load, so the
/// panic never ships.
pub fn loaded() -> &'static Loaded {
    static LOADED: OnceLock<Loaded> = OnceLock::new();
    LOADED.get_or_init(|| load(crate::embedded::FILES).unwrap_or_else(|e| panic!("{e}")))
}

// ─── The yaml as written ─────────────────────────────────────────────────────

/// Any scalar as text: `default: true` is natural yaml, and every answer ends up in an
/// environment variable.
#[derive(Deserialize)]
#[serde(untagged)]
enum Scalar {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

impl Scalar {
    fn text(&self) -> String {
        match self {
            Scalar::Bool(b) => b.to_string(),
            Scalar::Int(i) => i.to_string(),
            Scalar::Float(f) => f.to_string(),
            Scalar::Str(s) => s.clone(),
        }
    }
}

/// `when:` as one line or a list.
#[derive(Deserialize, Default)]
#[serde(untagged)]
enum When {
    #[default]
    None,
    One(String),
    Many(Vec<String>),
}

impl When {
    fn lines(&self) -> Vec<&str> {
        match self {
            When::None => Vec::new(),
            When::One(s) => vec![s.as_str()],
            When::Many(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

/// `options:` as a list or as the function that prints one.
#[derive(Deserialize, Default)]
#[serde(untagged)]
enum Options {
    #[default]
    None,
    From(String),
    Listed(Vec<String>),
}

impl Options {
    /// The written list or the function, the other one empty.
    fn read(self, functions: &BTreeSet<String>) -> Result<(Vec<String>, Option<Shell>), String> {
        match self {
            Options::None => Ok((Vec::new(), None)),
            Options::Listed(list) => Ok((list, None)),
            Options::From(expr) => shell(&expr, functions)
                .map(|from| (Vec::new(), Some(from)))
                .map_err(|e| format!("options: {e}")),
        }
    }
}

/// A map in written order, which orders the settings and the tasks.
struct Ordered<T>(Vec<(String, T)>);

impl<T> Default for Ordered<T> {
    fn default() -> Self {
        Ordered(Vec::new())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visit<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Visit<T> {
            type Value = Ordered<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a map")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Ordered<T>, A::Error> {
                let mut out = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    out.push(entry);
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(Visit(std::marker::PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProductFile {
    actions: BTreeMap<String, ActionFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct ModuleFile {
    title: String,
    start: Option<String>,
    confirm: Option<String>,
    report: Option<String>,
    #[serde(default)]
    requires: Vec<String>,
    dashboard: Vec<String>,
    #[serde(default)]
    errors: BTreeMap<i32, String>,
    #[serde(default)]
    actions: BTreeMap<String, ActionFile>,
    #[serde(default)]
    tasks: Ordered<TaskFile>,
    #[serde(default)]
    presets: Vec<PresetFile>,
    #[serde(default)]
    settings: Ordered<Vec<SettingFile>>,
    #[serde(default)]
    derived: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct PresetFile {
    title: String,
    description: Option<String>,
    #[serde(default)]
    values: BTreeMap<String, Scalar>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct SettingFile {
    name: String,
    #[serde(rename = "type")]
    kind: Kind,
    title: String,
    description: Option<String>,
    #[serde(default)]
    optional: bool,
    default: Option<Scalar>,
    #[serde(default)]
    options: Options,
    prefill: Option<String>,
    apply: Option<String>,
    check: Option<String>,
    #[serde(default)]
    first: bool,
    #[serde(default)]
    filter: Filter,
    pattern: Option<String>,
    error: Option<String>,
    #[serde(default)]
    when: When,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct TaskFile {
    title: String,
    #[serde(default)]
    when: When,
    asks: Option<SettingFile>,
    confirm: Option<String>,
    #[serde(default)]
    yes_after: Vec<String>,
    #[serde(default)]
    allow_failure: bool,
    #[serde(default)]
    errors: BTreeMap<i32, String>,
    #[serde(default)]
    texts: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct ActionFile {
    title: String,
    description: Option<String>,
    group: Option<String>,
    error: Option<String>,
    run: String,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    on: ActionOnFile,
    #[serde(default)]
    inputs: Vec<SettingFile>,
    confirm: Option<String>,
    report: Option<String>,
    #[serde(default)]
    tty: bool,
    #[serde(default)]
    errors: BTreeMap<i32, String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct ActionOnFile {
    #[serde(default)]
    failure: Vec<String>,
}

// ─── Loading ─────────────────────────────────────────────────────────────────

struct Files<'a>(&'a [(&'a str, &'a [u8])]);

impl Files<'_> {
    fn has(&self, path: &str) -> bool {
        self.0.iter().any(|(f, _)| *f == path)
    }

    fn text(&self, path: &str) -> Result<&str, String> {
        let (_, bytes) = self
            .0
            .iter()
            .find(|(f, _)| *f == path)
            .ok_or_else(|| format!("{path}: no such file"))?;
        std::str::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8"))
    }

    /// The top folders, in name order.
    fn dirs(&self) -> BTreeSet<&str> {
        self.0
            .iter()
            .filter_map(|(f, _)| f.split_once('/'))
            .map(|(dir, _)| dir)
            .collect()
    }
}

fn yaml<T: for<'de> Deserialize<'de>>(files: &Files, path: &str) -> Result<T, String> {
    serde_saphyr::from_str(files.text(path)?).map_err(|e| format!("{path}: {e}"))
}

/// Refuses what would only fail mid-run: a function missing in lib.sh, a condition on an unknown
/// variable, a task without its script and a named action that does not exist.
pub fn load(files: &[(&str, &[u8])]) -> Result<Loaded, String> {
    let files = Files(files);
    let functions = functions(files.text(LIB)?);
    let product: ProductFile = yaml(&files, PRODUCT)?;
    let shared = actions(product.actions, PRODUCT, &functions)?;
    let mut modules = Vec::new();
    for id in files.dirs() {
        if files.has(&format!("{id}/{MODULE}")) {
            modules.push(module(&files, id, &functions, &shared)?);
        }
    }
    Ok(Loaded {
        modules,
        online: shell(ONLINE, &functions)?,
    })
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

/// A lib.sh function written `name()`.
fn shell(expr: &str, functions: &BTreeSet<String>) -> Result<Shell, String> {
    let expr = expr.trim();
    let Some(name) = expr.strip_suffix("()").filter(|n| is_name(n)) else {
        return Err(format!("{expr:?} is not written name()"));
    };
    if !functions.contains(name) {
        return Err(format!("{name}() is not a function in {LIB}"));
    }
    Ok(Shell::Call(name.to_string()))
}

fn opt_shell(
    expr: &Option<String>,
    key: &str,
    functions: &BTreeSet<String>,
) -> Result<Option<Shell>, String> {
    match expr {
        Some(e) => shell(e, functions)
            .map(Some)
            .map_err(|err| format!("{key}: {err}")),
        None => Ok(None),
    }
}

fn reflow_opt(s: &Option<String>) -> Option<String> {
    s.as_deref().map(text::reflow).filter(|t| !t.is_empty())
}

fn errors(e: BTreeMap<i32, String>) -> BTreeMap<i32, String> {
    e.into_iter()
        .map(|(code, text)| (code, text::reflow(&text)))
        .collect()
}

fn when(w: &When) -> Result<Vec<Condition>, String> {
    w.lines()
        .into_iter()
        .map(|line| Condition::parse(line).map_err(|e| format!("when: {e}")))
        .collect()
}

fn setting(f: SettingFile, group: &str, functions: &BTreeSet<String>) -> Result<Setting, String> {
    let fail = |e: String| format!("{}: {e}", f.name);
    let pattern = match &f.pattern {
        Some(p) => Some(Regex::new(p).map_err(|e| fail(format!("pattern: {e}")))?),
        None => None,
    };
    let prefill = opt_shell(&f.prefill, "prefill", functions).map_err(fail)?;
    let apply = opt_shell(&f.apply, "apply", functions).map_err(fail)?;
    let check = opt_shell(&f.check, "check", functions).map_err(fail)?;
    let when = when(&f.when).map_err(fail)?;
    let (options, options_from) = f.options.read(functions).map_err(fail)?;
    Ok(Setting {
        name: f.name,
        kind: f.kind,
        title: text::reflow(&f.title),
        description: text::reflow(f.description.as_deref().unwrap_or_default()),
        group: text::reflow(group),
        optional: f.optional,
        default: f.default.as_ref().map(Scalar::text).unwrap_or_default(),
        options,
        options_from,
        prefill,
        apply,
        check,
        first: f.first,
        filter: f.filter,
        pattern,
        error: reflow_opt(&f.error),
        when,
    })
}

fn module(
    files: &Files,
    id: &str,
    functions: &BTreeSet<String>,
    shared: &[Action],
) -> Result<Module, String> {
    let file = format!("{id}/{MODULE}");
    let f: ModuleFile = yaml(files, &file)?;
    let m = |e: String| format!("{file}: {e}");

    let mut settings = Vec::new();
    for (group, list) in f.settings.0 {
        for s in list {
            settings.push(setting(s, &group, functions).map_err(m)?);
        }
    }
    let mut derived = Vec::new();
    for (name, from) in f.derived {
        let from = shell(&from, functions).map_err(|e| m(format!("derived: {name}: {e}")))?;
        derived.push(Derived { name, from });
    }
    let tasks = tasks(files, id, f.tasks, functions)?;
    let mut actions = shared.to_vec();
    actions.extend(self::actions(f.actions, &file, functions)?);
    actions.sort_by(|a, b| a.id.cmp(&b.id));

    let module = Module {
        id: id.to_string(),
        title: text::reflow(&f.title),
        start: text::reflow(f.start.as_deref().unwrap_or("Start")),
        confirm: reflow_opt(&f.confirm),
        report: reflow_opt(&f.report),
        requires: f.requires,
        dashboard: (f.dashboard.into_iter())
            .map(|name| match name.as_str() {
                "start" => Entry::Start,
                "settings" => Entry::Settings,
                "reset" => Entry::Reset,
                _ => Entry::Action(name),
            })
            .collect(),
        errors: errors(f.errors),
        presets: (f.presets.iter())
            .map(|p| Preset {
                title: text::reflow(&p.title),
                description: text::reflow(p.description.as_deref().unwrap_or_default()),
                values: (p.values.iter())
                    .map(|(k, v)| (k.clone(), v.text()))
                    .collect(),
            })
            .collect(),
        settings,
        derived,
        tasks,
        actions,
    };

    // Checked once every name is known, so a setting may depend on a later one.
    let names = module.declared();
    let unknown = (module.settings.iter().map(|s| &s.when))
        .chain(module.tasks.iter().map(|t| &t.when))
        .chain((module.actions.iter().flat_map(|a| &a.inputs)).map(|s| &s.when))
        .flatten()
        .find(|c| !names.contains(&c.name.as_str()));
    if let Some(c) = unknown {
        return Err(m(format!("when: no such variable: {}", c.name)));
    }
    // A placeholder shows its value on screen and in the log.
    let secret = |name: &str| {
        (module.settings.iter())
            .chain(module.actions.iter().flat_map(|a| &a.inputs))
            .any(|s| s.name == name && s.kind.secret())
    };
    let filled = (module.confirm.iter())
        .chain(&module.report)
        .chain(module.errors.values())
        .chain((module.tasks.iter()).flat_map(|t| t.confirm.iter().chain(t.errors.values())))
        .chain(module.actions.iter().flat_map(|a| {
            (a.error.iter())
                .chain(&a.confirm)
                .chain(&a.report)
                .chain(a.errors.values())
        }));
    let shown = (filled.flat_map(|t| text::names(t)))
        .find(|name| !names.contains(&name.as_str()) || secret(name));
    if let Some(name) = shown {
        return Err(m(format!(
            "{{{{{name}}}}} is not a variable of this module, or a password"
        )));
    }
    let rows = module.dashboard.iter().filter_map(|e| match e {
        Entry::Action(name) => Some(name.as_str()),
        _ => None,
    });
    let missing = (module.requires.iter().map(String::as_str))
        .chain(rows)
        .chain((module.actions.iter().flat_map(|a| &a.on_failure)).map(String::as_str))
        .chain(LEAVE)
        .chain(SUCCESS)
        .find(|name| module.action(name).is_none());
    if let Some(name) = missing {
        return Err(m(format!("no such action: {name}")));
    }
    Ok(module)
}

/// Tasks under `tasks:` in file order, which is run order, each with a `tasks/<task>/task.sh`.
fn tasks(
    files: &Files,
    dir: &str,
    tasks: Ordered<TaskFile>,
    functions: &BTreeSet<String>,
) -> Result<Vec<Task>, String> {
    let mut out = Vec::new();
    for (id, f) in tasks.0 {
        let at = |e: String| format!("{dir}/{MODULE}: tasks: {id}: {e}");
        let tdir = format!("{dir}/tasks/{id}");
        if !files.has(&format!("{tdir}/task.sh")) {
            return Err(format!("{tdir}: no task.sh"));
        }
        let asks = match f.asks {
            Some(a) => Some(setting(a, "", functions).map_err(|e| at(format!("asks: {e}")))?),
            None => None,
        };
        let when = when(&f.when).map_err(at)?;
        out.push(Task {
            id,
            dir: tdir,
            title: text::reflow(&f.title),
            when,
            asks,
            confirm: reflow_opt(&f.confirm),
            yes_after: f.yes_after,
            allow_failure: f.allow_failure,
            errors: errors(f.errors),
            texts: (f.texts.iter())
                .map(|(name, text)| (name.clone(), text::reflow(text)))
                .collect(),
        });
    }
    Ok(out)
}

fn actions(
    map: BTreeMap<String, ActionFile>,
    file: &str,
    functions: &BTreeSet<String>,
) -> Result<Vec<Action>, String> {
    let mut out = Vec::new();
    for (id, f) in map {
        let at = |e: String| format!("{file}: actions: {id}: {e}");
        let run = shell(&f.run, functions).map_err(|e| at(format!("run: {e}")))?;
        let mut requires = Vec::new();
        for check in &f.requires {
            requires.push(shell(check, functions).map_err(|e| at(format!("requires: {e}")))?);
        }
        let mut inputs = Vec::new();
        for s in f.inputs {
            inputs.push(setting(s, "", functions).map_err(at)?);
        }
        out.push(Action {
            id,
            run,
            title: text::reflow(&f.title),
            description: text::reflow(f.description.as_deref().unwrap_or_default()),
            group: f.group,
            error: reflow_opt(&f.error),
            requires,
            on_failure: f.on.failure,
            inputs,
            confirm: reflow_opt(&f.confirm),
            report: reflow_opt(&f.report),
            tty: f.tty,
            errors: errors(f.errors),
        });
    }
    Ok(out)
}
