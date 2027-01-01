//! The declarations of the Installer and the Recovery, `<id>/<id>.yaml`, read once. Nothing
//! outside this module knows the yaml.

mod condition;
pub mod text;

pub use condition::When;

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::OnceLock;

use regex_lite::Regex;
use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use text::Text;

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

/// What the program opens, each a folder of the product with a yaml and a script of its name.
pub const MODULES: [&str; 2] = ["installer", "recovery"];
/// What every script sources.
const LIB: &str = "runtime/lib.sh";

/// The functions the interface calls beyond those the yaml names.
pub const ONLINE: &str = "check_online";
pub const MACHINE: &str = "validate_machine";
const ACTION: &str = "process_action";
/// The status a script stops with for want of internet, `EXIT_OFFLINE` there.
pub const OFFLINE: i32 = 3;
/// The actions offered on leaving, after a successful run and where the gate finds no internet.
pub const LEAVE: [&str; 2] = ["restart", "shutdown"];
pub const SUCCESS: [&str; 1] = ["chroot"];
pub const CONNECT: [&str; 1] = ["wifi"];

// ─── The model ───────────────────────────────────────────────────────────────

/// A function of the script, the only shell the yaml names.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub struct Shell(pub String);

impl TryFrom<String> for Shell {
    type Error = String;

    fn try_from(expr: String) -> Result<Shell, String> {
        match expr.strip_suffix("()").filter(|n| is_name(n)) {
            Some(name) => Ok(Shell(name.to_string())),
            None => Err(format!("{expr:?} is not written name()")),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    #[serde(skip)]
    pub id: String,
    pub title: Text,
    /// Title of the dashboard row that starts the run.
    pub start: Text,
    /// Asked after the passwords, before the run: the question, then the consequence.
    pub confirm: Option<Text>,
    /// Shown after a finished run, the headline first.
    pub report: Option<Text>,
    pub dashboard: Vec<Entry>,
    /// Text per exit status of any of its scripts, the headline first.
    #[serde(default)]
    pub errors: BTreeMap<i32, Text>,
    #[serde(default)]
    pub presets: Vec<Preset>,
    /// Under their group in the yaml, which is their dashboard heading.
    #[serde(default, deserialize_with = "settings")]
    pub settings: Vec<Setting>,
    /// Those on the page behind the dashboard. Loading moves them to the end of `settings`.
    #[serde(default, deserialize_with = "settings")]
    more: Vec<Setting>,
    /// What the interface adds to tasks of the script, by their id.
    #[serde(default)]
    pub tasks: BTreeMap<String, Task>,
    #[serde(default)]
    pub actions: BTreeMap<String, Action>,
}

/// A dashboard row: built in, or an action by name.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(from = "String")]
pub enum Entry {
    Start,
    Settings,
    More,
    Reset,
    Action(String),
}

impl From<String> for Entry {
    fn from(name: String) -> Entry {
        match name.as_str() {
            "start" => Entry::Start,
            "settings" => Entry::Settings,
            "more" => Entry::More,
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
    /// Never shown.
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

/// The answers of a list: each value with its name, or printed by a function.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(untagged)]
pub enum Options {
    #[default]
    None,
    From(Shell),
    Listed(#[serde(deserialize_with = "written")] Vec<(String, String)>),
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
    /// On the page behind the dashboard.
    #[serde(skip)]
    pub more: bool,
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
    /// Functions that must succeed for this one to be asked before a run or an action.
    #[serde(default)]
    pub requires: Vec<Shell>,
    /// Asked before every run and never stored, as a password is.
    #[serde(default)]
    transient: bool,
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

    /// Stored and shown on the dashboard. Any other is asked right before the run that needs it,
    /// then forgotten.
    pub fn kept(&self) -> bool {
        !self.transient && !self.kind.secret()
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
        (set.into_iter().flatten().chain(from)).chain(&self.requires)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Task {
    /// Text per exit status the task chooses, the headline first.
    #[serde(default)]
    pub errors: BTreeMap<i32, Text>,
    /// Variables the run gets in the interface language, for text the task writes into the
    /// system.
    #[serde(default)]
    pub texts: BTreeMap<String, Text>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Action {
    #[serde(skip)]
    pub id: String,
    /// A function of the script, exit 0 is success.
    pub run: Shell,
    pub title: Text,
    /// Text under its row. Choosing the row is the consent, so it states what leaves the
    /// machine.
    #[serde(default)]
    pub description: Text,
    /// Dashboard heading.
    pub group: Option<Text>,
    /// Headline of a failure without a text of its own.
    pub error: Option<Text>,
    /// Functions that must succeed for this one to be offered.
    #[serde(default)]
    pub requires: Vec<Shell>,
    /// Opened on failure: the first one this machine offers.
    #[serde(default)]
    pub on_failure: Vec<String>,
    /// Asked before it runs, a page each, kept for this session only.
    #[serde(default)]
    pub inputs: Vec<Setting>,
    /// Asked after the inputs: the question, then the consequence.
    pub confirm: Option<Text>,
    /// Shown after success, the headline first.
    pub report: Option<Text>,
    /// Runs in the terminal instead of a page.
    #[serde(default)]
    pub tty: bool,
    #[serde(default)]
    pub errors: BTreeMap<i32, Text>,
}

impl Module {
    /// Its script in the product.
    pub fn script(&self) -> String {
        script(&self.id)
    }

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

    /// Every question: settings and action inputs.
    pub fn questions(&self) -> impl Iterator<Item = &Setting> {
        (self.settings.iter()).chain(self.actions.values().flat_map(|a| &a.inputs))
    }

    /// Texts filled from the answers.
    fn filled(&self) -> impl Iterator<Item = &Text> {
        let tasks = self.tasks.values().flat_map(|t| t.errors.values());
        let actions = self.actions.values().flat_map(|a| {
            let said = [&a.error, &a.confirm, &a.report];
            said.into_iter().flatten().chain(a.errors.values())
        });
        (self.confirm.iter().chain(&self.report))
            .chain(self.errors.values())
            .chain(tasks)
            .chain(actions)
    }

    /// Every text: what a catalog translates.
    #[cfg(test)]
    pub fn texts(&self) -> impl Iterator<Item = &Text> {
        let presets = self.presets.iter().flat_map(|p| [&p.title, &p.description]);
        let questions = self.questions().flat_map(|s| {
            [&s.title, &s.description, &s.group]
                .into_iter()
                .chain(&s.error)
        });
        let tasks = self.tasks.values().flat_map(|t| t.texts.values());
        let actions = (self.actions.values())
            .flat_map(|a| [&a.title, &a.description].into_iter().chain(&a.group));
        ([&self.title, &self.start].into_iter().chain(self.filled()))
            .chain(presets)
            .chain(questions)
            .chain(tasks)
            .chain(actions)
    }
}

/// The embedded module `id`, loaded once. The tests fail on one that does not load, so the panic
/// never ships.
pub fn module(id: &str) -> Option<&'static Module> {
    static LOADED: [OnceLock<Module>; MODULES.len()] = [const { OnceLock::new() }; MODULES.len()];
    let at = MODULES.iter().position(|m| *m == id)?;
    let open = || load(crate::embedded::FILES, id).unwrap_or_else(|e| panic!("{e}"));
    Some(LOADED[at].get_or_init(open))
}

// ─── Reading ─────────────────────────────────────────────────────────────────

/// A map in written order.
fn written<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Vec<(String, T)>, D::Error> {
    struct Visit<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Visit<T> {
        type Value = Vec<(String, T)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            std::iter::from_fn(|| map.next_entry().transpose()).collect()
        }
    }
    d.deserialize_map(Visit(PhantomData))
}

/// The groups in written order, which is the order of the dashboard.
fn settings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Setting>, D::Error> {
    let groups: Vec<(String, Vec<Setting>)> = written(d)?;
    let settings = groups.into_iter().flat_map(|(name, mut group)| {
        (group.iter_mut()).for_each(|s| s.group = Text::from(name.clone()));
        group
    });
    Ok(settings.collect())
}

fn pattern<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Regex>, D::Error> {
    let pattern = String::deserialize(d)?;
    Regex::new(&pattern).map(Some).map_err(D::Error::custom)
}

type Files<'a> = [(&'a str, &'a [u8])];

fn read<'a>(files: &Files<'a>, path: &str) -> Result<&'a str, String> {
    let found = files.iter().find(|(f, _)| *f == path);
    let (_, bytes) = found.ok_or_else(|| format!("{path}: no such file"))?;
    std::str::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8"))
}

fn script(id: &str) -> String {
    format!("{id}/{id}.sh")
}

fn load(files: &Files, id: &str) -> Result<Module, String> {
    let declared = format!("{id}/{id}.yaml");
    let named = |e: String| format!("{declared}: {e}");
    let mut module: Module =
        serde_saphyr::from_str(read(files, &declared)?).map_err(|e| named(e.to_string()))?;
    module.id = id.to_string();
    let more = std::mem::take(&mut module.more).into_iter();
    (module.settings).extend(more.map(|s| Setting { more: true, ..s }));
    for (id, action) in &mut module.actions {
        action.id = id.clone();
    }
    let script = read(files, &module.script())?;
    let mut known = functions(read(files, LIB)?);
    known.extend(functions(script));
    check(&module, &known).map_err(named)?;
    let tasks = crate::script::titles(script);
    match module
        .tasks
        .keys()
        .find(|id| !tasks.iter().any(|t| t.id == **id))
    {
        Some(id) => Err(named(format!("no such task: {id}"))),
        None => Ok(module),
    }
}

/// Refuses what would only fail mid-run: a missing function, a condition or a text on
/// an unknown variable and a named action that does not exist.
fn check(module: &Module, functions: &BTreeSet<String>) -> Result<(), String> {
    let actions = (module.actions.values()).flat_map(|a| a.requires.iter().chain([&a.run]));
    let mut shells = (module.questions().flat_map(Setting::shells))
        .chain(actions)
        .map(|shell| shell.0.as_str())
        .chain([ONLINE, MACHINE, ACTION]);
    if let Some(name) = shells.find(|name| !functions.contains(*name)) {
        let script = module.script();
        return Err(format!("{name}() is not a function in {script} or {LIB}"));
    }
    let names: BTreeSet<&str> = module.questions().map(|s| s.name.as_str()).collect();
    let mut conditions = module.questions().flat_map(|s| &s.when.0);
    if let Some(c) = conditions.find(|c| !names.contains(c.name.as_str())) {
        return Err(format!("when: no such variable: {}", c.name));
    }
    // A placeholder shows its value on screen and in the log.
    let secret = |name: &str| (module.questions()).any(|s| s.name == name && s.kind.secret());
    let mut shown = module.filled().flat_map(|t| text::names(t));
    if let Some(name) = shown.find(|n| !names.contains(n.as_str()) || secret(n)) {
        return Err(format!(
            "{{{{{name}}}}} is not a variable of the yaml, or a password"
        ));
    }
    let rows = module.dashboard.iter().filter_map(|e| match e {
        Entry::Action(name) => Some(name.as_str()),
        _ => None,
    });
    let mut named = (module.actions.values().flat_map(|a| &a.on_failure))
        .map(String::as_str)
        .chain(rows)
        .chain(LEAVE)
        .chain(SUCCESS)
        .chain(CONNECT);
    match named.find(|name| !module.actions.contains_key(*name)) {
        Some(name) => Err(format!("no such action: {name}")),
        None => Ok(()),
    }
}

/// Functions a script defines, parsed, not run.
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

    /// What would only fail mid-run is refused on loading.
    #[test]
    fn a_name_that_leads_nowhere_is_refused() {
        let product = |path| read(crate::embedded::FILES, path).unwrap().as_bytes();
        let files = |yaml: &'static str| {
            [
                ("installer/installer.yaml", yaml.as_bytes()),
                ("installer/installer.sh", product("installer/installer.sh")),
                (LIB, product(LIB)),
            ]
        };
        const ROWS: &str = "title: X\nstart: Y\ndashboard: [start]\n";
        for (rest, why) in [
            ("tasks: {nope: {}}", "no such action: restart"),
            ("actions: {wifi: {title: X, run: nope()}}", "nope() is not"),
            ("report: '{{NOPE}}'", "{{NOPE}} is not"),
            ("nope: 1", "nope"),
        ] {
            let yaml: &'static str = format!("{ROWS}{rest}\n").leak();
            let refused = load(&files(yaml), "installer").unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
    }
}
