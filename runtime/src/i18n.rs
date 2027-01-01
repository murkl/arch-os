//! English source strings, other languages from `po/<code>.po`. The English text is the
//! msgid, so a missing translation shows English.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const SOURCE: &str = "en";

/// Percentage of its texts a catalog has to translate before its language exists.
const THRESHOLD: usize = 80;

/// `name` is the endonym, the catalog's translation of "English".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lang {
    pub code: String,
    pub name: String,
}

struct Catalog {
    lang: Lang,
    messages: HashMap<String, &'static str>,
}

/// None below the threshold, where the language counts as missing everywhere.
fn catalog(code: &str, src: &str) -> Option<Catalog> {
    let (translated, total) = parse_po(src);
    if translated.is_empty() || translated.len() * 100 < total * THRESHOLD {
        return None;
    }
    let messages: HashMap<String, &'static str> = translated
        .into_iter()
        .map(|(k, v)| (k, &*Box::leak(v.into_boxed_str())))
        .collect();
    let name = messages
        .get("English")
        .map(|n| n.to_string())
        .unwrap_or_else(|| code.to_uppercase());
    Some(Catalog {
        lang: Lang {
            code: code.to_string(),
            name,
        },
        messages,
    })
}

/// The source language first, then the embedded catalogs by endonym.
fn catalogs() -> &'static [Catalog] {
    static ALL: OnceLock<Vec<Catalog>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = vec![Catalog {
            lang: Lang {
                code: SOURCE.into(),
                name: "English".into(),
            },
            messages: HashMap::new(),
        }];
        let mut found: Vec<Catalog> = crate::embedded::FILES
            .iter()
            .filter_map(|(path, bytes)| {
                let code = path.strip_prefix("po/")?.strip_suffix(".po")?;
                catalog(code, std::str::from_utf8(bytes).ok()?)
            })
            .collect();
        found.sort_by(|a, b| a.lang.name.cmp(&b.lang.name));
        all.extend(found);
        all
    })
}

pub fn langs() -> Vec<Lang> {
    catalogs().iter().map(|c| c.lang.clone()).collect()
}

static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Held by tests that set the language or read English text, since they share one process.
#[cfg(test)]
pub static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// An unknown code selects the source language.
pub fn set(code: &str) {
    let at = catalogs()
        .iter()
        .position(|c| c.lang.code == code)
        .unwrap_or(0);
    CURRENT.store(at, Ordering::Relaxed);
}

pub fn current() -> &'static Lang {
    &catalogs()[CURRENT.load(Ordering::Relaxed)].lang
}

/// The catalog for a locale such as `de_DE.UTF-8` or `de`: exact code first, then the part
/// before the underscore.
pub fn matched(locale: &str) -> Option<&'static str> {
    matched_in(locale, catalogs().iter().map(|c| c.lang.code.as_str()))
}

fn matched_in<'a>(locale: &str, codes: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
    let locale = locale.trim().to_lowercase();
    let locale = locale
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .replace('-', "_");
    if locale.is_empty() || locale == "c" || locale == "posix" {
        return None;
    }
    let exact = codes.clone().find(|c| c.eq_ignore_ascii_case(&locale));
    let base = locale.split('_').next().unwrap_or_default();
    exact.or_else(|| codes.clone().find(|c| c.eq_ignore_ascii_case(base)))
}

/// The message language from the environment, in gettext's order.
pub fn detect() -> &'static str {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .and_then(|v| matched(&v))
        .unwrap_or(SOURCE)
}

pub fn t(msgid: &str) -> String {
    tr(msgid).to_string()
}

fn tr(msgid: &str) -> &str {
    let at = CURRENT.load(Ordering::Relaxed);
    if at == 0 {
        return msgid;
    }
    catalogs()[at].messages.get(msgid).copied().unwrap_or(msgid)
}

/// Translates, then fills `{{name}}` placeholders.
pub fn tf(msgid: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = tr(msgid).to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{{{name}}}}}"), &value.to_string());
    }
    out
}

/// msgid → msgstr, without the header and without what is untranslated or marked as fuzzy, which
/// nobody has confirmed. With the number of all entries but the header.
fn parse_po(src: &str) -> (HashMap<String, String>, usize) {
    let mut map = HashMap::new();
    let mut total = 0;
    let (mut id, mut text) = (None::<String>, None::<String>);
    let mut fuzzy = false;
    for line in src.lines().map(str::trim).chain([""]) {
        let begins = line.starts_with('#') || line.starts_with("msgid ");
        if line.is_empty() || begins && text.is_some() {
            if let (Some(id), Some(text)) = (id.take(), text.take())
                && !id.is_empty()
            {
                total += 1;
                if !fuzzy && !text.is_empty() {
                    map.insert(id, text);
                }
            }
            fuzzy = false;
        }
        if let Some(flags) = line.strip_prefix("#,") {
            fuzzy |= flags.split(',').any(|flag| flag.trim() == "fuzzy");
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            id = Some(unquote(rest));
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            text = Some(unquote(rest));
        } else if line.starts_with('"')
            && let Some(open) = text.as_mut().or(id.as_mut())
        {
            *open += &unquote(line);
        }
    }
    (map, total)
}

/// One quote off each end, a quote before the closing one is text.
fn unquote(s: &str) -> String {
    let s = s.trim();
    let inner = s.strip_prefix('"').unwrap_or(s);
    let inner = inner.strip_suffix('"').unwrap_or(inner);
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiline_entries_and_escapes() {
        let po = r#"
msgid ""
msgstr "Content-Type: text/plain; charset=UTF-8\n"

msgid "One"
msgstr "Eins"

msgid ""
"Two "
"lines\n"
msgstr ""
"Zwei "
"\"Zeilen\"\n"

msgid "Say \"hi\""
msgstr "Sag \"hallo\""

msgid "Open"
msgstr ""
"#;
        let (map, _) = parse_po(po);
        assert_eq!(
            map.get("Say \"hi\"").map(String::as_str),
            Some("Sag \"hallo\""),
            "a quote at the end is text"
        );
        assert_eq!(map.get("One").map(String::as_str), Some("Eins"));
        assert_eq!(
            map.get("Two lines\n").map(String::as_str),
            Some("Zwei \"Zeilen\"\n")
        );
        assert!(
            !map.contains_key("Open"),
            "untranslated entries fall back to English"
        );
        assert!(!map.contains_key(""), "the header is no entry");
    }

    #[test]
    fn what_nobody_translated_or_confirmed_stays_english() {
        // As msgmerge and Weblate write it.
        let po = r#"# Translators:
# Jane Doe <jane@example.org>, 2026.
msgid ""
msgstr ""
"Last-Translator: Jane Doe <jane@example.org>\n"
"Plural-Forms: nplurals=2; plural=n > 1;\n"
"X-Generator: Weblate 2026.12.2\n"

#. The language's own name.
msgid "English"
msgstr "Français"

msgid "Open"
msgstr ""

#, fuzzy
#| msgid "Close {{NAME}}"
msgid "Close {{NAME}}?"
msgstr "Fermer {{NAME}}"
# Checked by a person.
msgid "Close"
msgstr "Fermer"

#, no-wrap, fuzzy
msgid "Wrapped"
msgstr ""
"Coupé"

msgid ""
"First line.\n"
"\n"
"A paragraph that is "
"wrapped."
msgstr ""
"Première ligne.\n"
"\n"
"Un paragraphe "
"coupé."

#, fuzzy
#~ msgid "Gone"
#~ msgstr "Parti"

#~ msgid "Gone too"
#~ msgstr "Parti aussi"

msgid "Last"
msgstr "Dernier"
"#;
        let (translated, total) = parse_po(po);
        assert_eq!(total, 7, "every entry but the header and the obsolete ones");
        let mut entries: Vec<_> = translated.into_iter().collect();
        entries.sort();
        let expected = [
            ("Close", "Fermer"),
            ("English", "Français"),
            (
                "First line.\n\nA paragraph that is wrapped.",
                "Première ligne.\n\nUn paragraphe coupé.",
            ),
            ("Last", "Dernier"),
        ];
        assert_eq!(entries, expected.map(|(id, text)| (id.into(), text.into())));
    }

    /// A catalog of 100 texts, the first `translated` of them with a translation.
    fn po(translated: usize) -> String {
        let mut po = String::from("msgid \"\"\nmsgstr \"Language: et\\n\"\n");
        for n in 0..100 {
            let text = if n < translated { "Tekst" } else { "" };
            po += &format!("\nmsgid \"Text {n}\"\nmsgstr \"{text}\"\n");
        }
        po
    }

    #[test]
    fn a_language_appears_from_the_threshold_on() {
        let fuzzy = po(THRESHOLD).replacen("\nmsgid \"Text 0\"", "\n#, fuzzy\nmsgid \"Text 0\"", 1);
        for (case, src, offered) in [
            ("no entry", String::new(), false),
            ("nothing translated", po(0), false),
            ("one text short", po(THRESHOLD - 1), false),
            ("one text unconfirmed", fuzzy, false),
            ("at the threshold", po(THRESHOLD), true),
            ("complete", po(100), true),
        ] {
            assert_eq!(catalog("et", &src).is_some(), offered, "{case}");
        }
    }

    #[test]
    fn matches_a_locale_to_a_catalog() {
        let codes = ["en", "de", "pt_BR"];
        for (locale, code) in [
            ("en_US.UTF-8", Some("en")),
            ("de_AT@euro", Some("de")),
            ("pt_BR.UTF-8", Some("pt_BR")),
            ("pt-br", Some("pt_BR")),
            ("fr_FR", None),
            ("C", None),
            ("", None),
        ] {
            assert_eq!(matched_in(locale, codes.into_iter()), code, "{locale}");
        }
    }

    #[test]
    fn finds_the_embedded_catalogs() {
        assert_eq!(matched("de_DE.UTF-8"), Some("de"));
    }

    #[test]
    fn fills_placeholders() {
        let _lang = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set(SOURCE);
        assert_eq!(
            tf("{{a}} of {{b}}", &[("a", &1), ("b", &"two")]),
            "1 of two"
        );
    }
}

/// A string literal's text starting after its opening quote, and the rest.
#[cfg(test)]
fn literal_at(src: &str) -> (String, &str) {
    let mut text = String::new();
    let mut chars = src.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return (text, &src[i + 1..]),
            '\\' => match chars.next() {
                Some((_, 'n')) => text.push('\n'),
                // The literal goes on at the next line's first word.
                Some((_, '\n')) => while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {},
                Some((_, other)) => text.push(other),
                None => {}
            },
            _ => text.push(c),
        }
    }
    (text, "")
}

/// The literals given to `t`, `tf` and `text` below `root`, in the order of the code.
#[cfg(test)]
fn literals(root: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut stack = vec![std::path::PathBuf::from(root)];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            let entries = std::fs::read_dir(&path).unwrap();
            let mut paths: Vec<_> = entries.map(|e| e.unwrap().path()).collect();
            // The last one is taken first.
            paths.sort_by(|a, b| b.cmp(a));
            stack.extend(paths);
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        // Code above the tests only, they translate texts of their own.
        let src = ["#[cfg(test)]\nmod ", "#[cfg(test)]\npub mod "]
            .iter()
            .filter_map(|m| src.find(m))
            .min()
            .map_or(src.as_str(), |at| &src[..at]);
        for (i, _) in src.match_indices('t') {
            let before = src[..i].chars().last().unwrap_or(' ');
            if before.is_alphanumeric() || before == '_' {
                continue;
            }
            let call = &src[i..];
            let text = ["t(", "tf(", "text("]
                .iter()
                .find_map(|f| call.strip_prefix(f));
            // rustfmt may put the literal on the next line.
            if let Some(literal) = text.and_then(|text| text.trim_start().strip_prefix('"')) {
                ids.push(literal_at(literal).0);
            }
        }
    }
    ids
}

/// Every msgid in use, each once: "English", then the interface's, then what each module's yaml
/// and script show, and what both scripts share.
#[cfg(test)]
fn used() -> Vec<String> {
    let mut ids = vec![String::from("English")];
    ids.extend(literals(concat!(env!("CARGO_MANIFEST_DIR"), "/src")));
    for module in crate::spec::MODULES.map(|id| crate::spec::module(id).unwrap()) {
        let declared = module.texts();
        ids.extend(declared.filter(|t| !t.is_empty()).map(|t| t.to_string()));
        let path = format!("{}/../{}", env!("CARGO_MANIFEST_DIR"), module.script());
        let script = std::fs::read_to_string(path).unwrap();
        ids.extend(crate::script::titles(&script).into_iter().map(|t| t.title));
        // `validate_require <function> "<message>"`, what the machine lacks.
        let required = script
            .split("validate_require ")
            .skip(1)
            .filter_map(|call| {
                let (_, message) = call.split_once('"')?;
                Some(literal_at(message).0)
            });
        ids.extend(required);
    }
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    ids
}

#[cfg(test)]
mod catalog {
    use super::*;

    const TEMPLATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../po/arch-os.pot");

    /// A string the way gettext writes it, a line of its own for each line of the text.
    fn quoted(text: &str) -> String {
        let lines: Vec<String> = text
            .split_inclusive('\n')
            .map(|line| line.replace('\\', "\\\\").replace('"', "\\\""))
            .map(|line| format!("\"{}\"\n", line.replace('\n', "\\n")))
            .collect();
        match &lines[..] {
            [line] => line.clone(),
            _ => format!("\"\"\n{}", lines.concat()),
        }
    }

    fn template() -> String {
        let mut pot = String::from(
            r#"# Texts of Arch OS, written by `make pot`.
#
msgid ""
msgstr ""
"Project-Id-Version: arch-os\n"
"Language: \n"
"MIME-Version: 1.0\n"
"Content-Type: text/plain; charset=UTF-8\n"
"Content-Transfer-Encoding: 8bit\n"
"#,
        );
        for id in used() {
            pot += "\n";
            if id == "English" {
                pot += "#. The language's own name, such as Deutsch or Français.\n";
            }
            pot += &format!("msgid {}msgstr \"\"\n", quoted(&id));
        }
        pot
    }

    fn placeholders(s: &str) -> Vec<String> {
        let mut v = crate::spec::text::names(s);
        v.sort();
        v
    }

    #[test]
    fn the_template_holds_every_text() {
        let template = template();
        if std::env::var_os("UPDATE_POT").is_some() {
            std::fs::write(TEMPLATE, &template).unwrap();
        }
        let file = std::fs::read_to_string(TEMPLATE).unwrap_or_default();
        assert!(
            file == template,
            "po/arch-os.pot is out of date, run `make pot`"
        );
    }

    #[test]
    fn a_translation_keeps_the_placeholders() {
        for (path, bytes) in crate::embedded::FILES {
            if !path.starts_with("po/") {
                continue;
            }
            for (id, text) in parse_po(std::str::from_utf8(bytes).unwrap()).0 {
                assert_eq!(
                    placeholders(&id),
                    placeholders(&text),
                    "placeholders in {path}: {id:?}"
                );
            }
        }
    }
}
