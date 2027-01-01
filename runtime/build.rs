// Embeds the modules and po/, so the binary is the whole program. Sets the version.
use std::path::{Path, PathBuf};
use std::{env, fs, process::Command};

const ROOT: &str = "..";
/// What the program needs at run time, this crate's own sources and the Recovery's image left out.
const PRODUCT: [&str; 9] = [
    "installer/installer.yaml",
    "installer/installer.sh",
    "installer/tasks",
    "installer/data",
    "recovery/recovery.yaml",
    "recovery/recovery.sh",
    "recovery/tasks",
    "runtime/lib.sh",
    "po",
];

/// `name` in the repository, or the files below it in name order. Dotfiles stay in: a task may
/// ship `.config/`.
fn files(name: &str, out: &mut Vec<String>) {
    let path = Path::new(ROOT).join(name);
    if path.is_file() {
        out.push(name.to_owned());
        return;
    }
    let mut entries: Vec<_> = fs::read_dir(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    entries.sort();
    for entry in entries {
        files(&format!("{name}/{entry}"), out);
    }
}

fn main() {
    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for name in PRODUCT {
        println!("cargo::rerun-if-changed={ROOT}/{name}");
        let mut found = Vec::new();
        files(name, &mut found);
        // The template is for the translators.
        found.retain(|f| !f.ends_with(".pot"));
        for f in found {
            code += &format!(
                "    (\"{f}\", include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{ROOT}/{f}\"))),\n"
            );
        }
    }
    code += "];\n";
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out.join("embedded.rs"), code).unwrap();

    // A release sets it. Other builds are a pre-release of the patch after the last release tag.
    let key = "ARCH_OS_VERSION";
    println!("cargo::rerun-if-env-changed={key}");
    println!("cargo::rerun-if-changed={ROOT}/.git/refs/tags");
    let version = match env::var(key) {
        Ok(v) if !v.is_empty() => {
            assert!(
                is_version(&v),
                "{key}={v:?} is not a version like 2.1.0 or 2.1.0-rc1"
            );
            v
        }
        _ => last_release()
            .map(|v| next_dev(&v))
            .unwrap_or_else(|| "0.0.0-dev".into()),
    };
    println!("cargo::rustc-env=VERSION={version}");
}

/// `2.1.0` or `2.1.0-rc1`.
fn is_version(v: &str) -> bool {
    let (release, pre) = v.split_once('-').unwrap_or((v, "dev"));
    let numbers: Vec<&str> = release.split('.').collect();
    numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && !pre.is_empty()
        && pre
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// The newest release tag before HEAD.
fn last_release() -> Option<String> {
    let out = Command::new("git")
        .args([
            "describe",
            "--tags",
            "--abbrev=0",
            "--match",
            "[0-9]*.[0-9]*.[0-9]*",
            // A pre-release is no release to count on from.
            "--exclude",
            "*-*",
        ])
        .output()
        .ok()?;
    let tag = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| tag.trim().to_owned())
}

/// `2.0.0` as `2.0.1-dev`.
fn next_dev(released: &str) -> String {
    let parts: Vec<u64> = released.split('.').filter_map(|p| p.parse().ok()).collect();
    let [major, minor, patch] = parts[..] else {
        panic!("the release tag {released:?} names no x.y.z");
    };
    format!("{major}.{minor}.{}-dev", patch + 1)
}
