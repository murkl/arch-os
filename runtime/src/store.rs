//! The answers and their file. Shell syntax (`KEY='value' # title`): editable on a bare live
//! system, sourced as is by scripts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::i18n::t;
use crate::spec::{self, Kind, Module, Options, Preset, Setting};

/// An answer that picks nothing.
pub const DASH: &str = "—";

pub struct Store {
    module: &'static Module,
    values: BTreeMap<String, String>,
    path: PathBuf,
    log: PathBuf,
    dry_run: bool,
    pub language: String,
}

impl Store {
    /// Answer file and log in `dir`.
    pub fn new(module: &'static Module, dir: &Path, dry_run: bool) -> Store {
        let mut values = BTreeMap::new();
        for s in module.questions() {
            values.insert(s.name.clone(), s.default.clone());
        }
        Store {
            module,
            values,
            path: dir.join(format!("{}.conf", module.id)),
            log: dir.join(format!("{}.log", module.id)),
            dry_run,
            language: String::new(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn log(&self) -> &Path {
        &self.log
    }

    pub fn dry_run(&self) -> bool {
        self.dry_run
    }

    /// No answer beyond those asked before the profiles, whatever the file holds: choosing the
    /// language writes it already.
    pub fn untouched(&self) -> bool {
        self.module
            .settings
            .iter()
            .filter(|s| !s.first && s.kept())
            .all(|s| self.get(&s.name) == s.default)
    }

    pub fn get(&self, name: &str) -> &str {
        self.values
            .get(name)
            .map(String::as_str)
            .unwrap_or_default()
    }

    /// Answer lookup for placeholders and conditions.
    pub fn getter(&self) -> impl Fn(&str) -> String + '_ {
        |name| self.get(name).to_string()
    }

    /// Every condition holds for the answers as they are.
    pub fn applies(&self, when: &spec::When) -> bool {
        self.module.holds(when, &self.getter())
    }

    /// Does not save, a value tried out is not a value settled.
    pub fn set(&mut self, name: &str, value: &str) {
        self.values.insert(name.to_string(), value.to_string());
    }

    /// A missing file is a first run. An invalid value stays for `missing` to ask again, as does a
    /// byte that is no UTF-8, from a damaged file or another encoding.
    pub fn load(&mut self) -> std::io::Result<()> {
        let raw = match std::fs::read(&self.path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        for line in String::from_utf8_lossy(&raw).lines() {
            let Some((name, value)) = parse_line(line) else {
                continue;
            };
            if name == spec::LANGUAGE {
                self.language = value;
            } else if let Some(s) = self.module.setting(&name)
                && s.kept()
            {
                self.values.insert(name, value);
            }
        }
        Ok(())
    }

    /// Writes in declaration order under each group, each answer with its title. What is asked
    /// before each run stays out, the next one must not read it back.
    pub fn save(&self) -> std::io::Result<()> {
        let mut out = format!("# {}\n", t("Answers, editable by hand."));
        entry(
            &mut out,
            spec::LANGUAGE,
            &self.language,
            t("Interface language"),
        );
        let mut group = "";
        for s in &self.module.settings {
            if !s.kept() {
                continue;
            }
            if *s.group != *group {
                group = &s.group;
                if !group.is_empty() {
                    out += &format!("\n# {}\n", t(group));
                }
            }
            entry(&mut out, &s.name, self.get(&s.name), t(&s.title));
        }
        write(&self.path, &out)
    }

    /// Back to defaults without a file, so the next run is a first run. The log stays, it records
    /// what was done to the machine.
    pub fn reset(&mut self) -> std::io::Result<()> {
        for s in &self.module.settings {
            self.values.insert(s.name.clone(), s.default.clone());
        }
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Every answer and the runtime's own, set over the inherited environment.
    /// Contains passwords, so it goes only to child processes.
    pub fn env(&self) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = Vec::new();
        for s in self.module.questions() {
            env.push((s.name.clone(), self.get(&s.name).to_string()));
        }
        env.push((spec::CONF.into(), self.path.display().to_string()));
        env.push((spec::LOG.into(), self.log.display().to_string()));
        env.push((spec::LANGUAGE.into(), self.language.clone()));
        env.push((spec::VERSION.into(), crate::version::version().into()));
        if self.dry_run {
            env.push((spec::DRY_RUN.into(), spec::TRUE.into()));
        }
        env
    }

    /// The preset's values become ordinary answers.
    pub fn apply(&mut self, preset: &Preset) {
        for (name, value) in &preset.values {
            self.values.insert(name.clone(), value.clone());
        }
    }

    /// Settings that apply and lack a valid answer, in declaration order, but for those asked
    /// before each run.
    pub fn missing(&self) -> Vec<&'static Setting> {
        self.module
            .settings
            .iter()
            .filter(|s| s.kept() && self.applies(&s.when))
            .filter(|s| self.invalid(s, self.get(&s.name)).is_some())
            .collect()
    }

    /// Missing settings asked before anything else.
    pub fn upfront(&self) -> Vec<&'static Setting> {
        self.missing().into_iter().filter(|s| s.first).collect()
    }

    /// Settings asked before each run and not answered yet, in declaration order.
    pub fn open(&self) -> Vec<&'static Setting> {
        self.module
            .settings
            .iter()
            .filter(|s| !s.kept() && self.get(&s.name).is_empty() && self.applies(&s.when))
            .collect()
    }

    /// Settings the dashboard shows, or the page behind it, in declaration order.
    pub fn visible(&self, more: bool) -> Vec<&'static Setting> {
        self.module
            .settings
            .iter()
            .filter(|s| s.more == more && s.kept() && self.applies(&s.when))
            .collect()
    }

    /// The error for an invalid value. Typed and hand-edited values follow the same rules.
    pub fn invalid(&self, s: &Setting, value: &str) -> Option<String> {
        if value.is_empty() {
            return (!s.optional).then(|| why(s));
        }
        let allowed = match (s.kind, &s.options) {
            (Kind::Bool, _) => value == spec::TRUE || value == spec::FALSE,
            // A custom entry is what an open list is for.
            (Kind::OpenList, _) => true,
            (_, Options::Listed(options)) => options.iter().any(|(v, _)| v == value),
            _ => true,
        };
        (!allowed || !s.matches(value)).then(|| why(s))
    }

    /// A bool in words, a listed answer by its name, an empty answer or none as a dash.
    pub fn display(&self, s: &Setting) -> String {
        match (self.get(&s.name), &s.options) {
            ("" | spec::NONE, _) => DASH.into(),
            (value, Options::Listed(options)) => (options.iter().find(|(v, _)| v == value))
                .map_or_else(|| value.into(), |(_, name)| name.clone()),
            (value, _) => label(value),
        }
    }

    /// Clears what is asked before each run, so no password stays in memory after the one that
    /// needed it.
    pub fn forget(&mut self) {
        for s in self.module.questions().filter(|s| !s.kept()) {
            self.values.remove(&s.name);
        }
    }
}

/// The setting's own error, else the broken rule.
fn why(s: &Setting) -> String {
    match &s.error {
        Some(e) => t(e),
        None if s.pattern.is_some() => t("Invalid format."),
        None => t("An answer is required."),
    }
}

/// `true`, `false` and `none` translated, anything else as is.
pub fn label(value: &str) -> String {
    match value {
        spec::TRUE => t("Yes"),
        spec::FALSE => t("No"),
        spec::NONE => t("None"),
        other => other.to_string(),
    }
}

fn entry(out: &mut String, name: &str, value: &str, title: String) {
    *out += &format!("{name}={}", quote(value));
    if !title.trim().is_empty() {
        *out += &format!(" # {}", title.trim());
    }
    out.push('\n');
}

/// Single quotes take no escapes, so a quote closes, escapes and reopens.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Written beside the file and renamed over it, so an interrupted run never leaves half a file.
/// 0600, since answers may be private.
fn write(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("conf.new");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(content.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// `KEY=value`, the value single-quoted, double-quoted or bare.
pub fn parse_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (name, rest) = line.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let rest = rest.trim_start();
    let value = if let Some(q) = rest.strip_prefix('\'') {
        unquote_single(q)
    } else if let Some(q) = rest.strip_prefix('"') {
        q.split('"').next().unwrap_or_default().to_string()
    } else {
        rest.split(' ')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    Some((name.to_string(), value))
}

fn unquote_single(mut s: &str) -> String {
    let mut out = String::new();
    loop {
        let Some(i) = s.find('\'') else {
            out.push_str(s);
            return out;
        };
        out.push_str(&s[..i]);
        let rest = &s[i + 1..];
        let Some(after) = rest.strip_prefix(r"\''") else {
            return out;
        };
        out.push('\'');
        s = after;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_round_trip() {
        for value in ["plain", "it's", "a 'b' c", "", "\"q\""] {
            let line = format!("X={} # title", quote(value));
            assert_eq!(
                parse_line(&line),
                Some(("X".into(), value.into())),
                "{line}"
            );
        }
        assert_eq!(
            parse_line("Y=\"two words\" # t"),
            Some(("Y".into(), "two words".into()))
        );
        assert_eq!(parse_line("Z=bare word"), Some(("Z".into(), "bare".into())));
        assert_eq!(parse_line("# comment"), None);
        assert_eq!(parse_line("=x"), None);
    }
}
