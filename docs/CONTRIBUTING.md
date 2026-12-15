# Contributing

`main` is the only long-lived branch. Every change returns to it as one squash commit. A release is a version tag.

## Development

```
sudo pacman -S --needed git make
```

```
make deps                    # the packages of the targets below
make test                    # cargo test: every module loaded, every catalog held to every text
make lint                    # clippy and shellcheck
make fmt                     # cargo fmt and shfmt
make run                     # the Installer from source
make run MODULE=recovery     # the Recovery from source
make run ARGS=--dry-run      # without touching the machine
make build                   # the program with every module embedded
make iso                     # program, Recovery image and ISO
make image                   # the images only, from the built program
make clean                   # removes every build output
```

**Note:** _Nothing is tested automatically. Build the ISO and install it in a virtual machine with UEFI before a merge._

### Layout

| Path | Holds |
| --- | --- |
| **[installer](../installer)** | Packages, tasks, questions |
| **[recovery](../recovery)** | Repair |
| **[lib.sh](../lib.sh)** | Functions for YAML and scripts |
| **[product.yaml](../product.yaml)** | Product name, look, actions shared by both modules |
| **[locales/](../locales)** | Translations |
| **[runtime](../runtime)** | The interface in Rust, with everything above embedded. **[➜ Schema](../runtime/README.md)** |
| **[iso](../iso)** | ISO and Recovery image. **[➜ Images](#images)** |

A module is `module.yaml` with its settings, actions and tasks, and a folder `tasks/<id>/` per task with `task.sh` and the files it writes in `data/`.

### Extending

| Addition | How |
| --- | --- |
| Option | A row under `settings:`, its list or suggestion as a function in `lib.sh`. Dependent tasks get `when:` |
| Task | An entry under `tasks:` in `module.yaml`, at its place in the run, and `tasks/<id>/task.sh`. **[➜ Commands](#commands)** |
| Check, row or way out | An entry under `actions:` with its `lib.sh` function, named under the module's `requires:`, `dashboard:` or `on:`. Shared with the Recovery: `product.yaml` |
| Profile | An entry under `presets:` |
| Language | **[➜ Adding a Language](#adding-a-language)** |

A check that only hides a row is a function under that action's `requires:`.

## Tasks

### Commands

- A shell builtin such as `command` cannot run through `arch-chroot`. `has_command` asks instead
- A command inverted with `!` never triggers the ERR trap. An `if` that exits does

### Templates

Every file a task writes into the new system lies in `data/` beside `task.sh` and is named after its target. `render` from `lib.sh` fills it, and `where` returns the folder.

```
render "$(where)/locale.conf" LOCALE="$ARCH_OS_LOCALE_LANG" >"${MNT}/etc/locale.conf"
```

- `{{NAME}}` is the only placeholder, filled from `NAME=value`, never from the environment
- An unfilled placeholder, an unused value or a stray `{{` fails the task
- A file without placeholders goes through `render` too
- A file goes into the drop-in directory of its program where one exists
- Boot entry templates lie in `recovery/data/`, since the Recovery writes them again

### Errors

| Kind | Example | Page shows |
| --- | --- | --- |
| Expected | No internet, wrong disk, damaged download | Headline and next step, translated |
| Broken script | A package Arch renamed, a tool with changed output | Module, task, script, line, function, command, exit code, output |

A script stops on an expected problem with `exit` and a status, worded under `errors:` in `module.yaml`. **[➜ Stopping on Purpose](../runtime/README.md#stopping-on-purpose)**

| Status | Meaning |
| --- | --- |
| `3` | No internet |
| `4` | GitHub unreachable |
| `5` | AUR unreachable |
| `10` and up | Defined by the task or action that uses it |

## Translating

**The English sentence is the key.** Each language has one catalog, `locales/<code>.po`, with every text on screen. A missing translation shows English, so a catalog works from its first entry.

- `make test` compares every catalog with every text. A reworded text and an unused entry fail until the catalog follows
- A placeholder such as `{{ARCH_OS_DISK}}` stays as it is. Blank lines between paragraphs stay too
- A text of several paragraphs is one entry: `msgid ""`, then one line per paragraph, with `\n` as in the file

### Adding a Language

```
cp locales/de.po locales/fr.po
```

Translate every `msgstr` and open a pull request. The language appears on the first page once its catalog exists. `msgid "English"` gets the language's own name, such as `Français`.

**Note:** _The console draws only Latin with accents, Greek and Cyrillic. Open an issue before starting on another script. **[➜ Console Glyphs](#console-glyphs)**_

## Images

`iso/build.sh` builds the Recovery image from Arch's `baseline` profile, then the ISO from `releng`, around the built program. Images carry the version the program reports. The ISO label is `ARCH_OS_` and that version, such as `ARCH_OS_2_1_0`.

| Path | Does |
| --- | --- |
| `iso/build.sh <arch-os> <dist-dir>` | Recovery image, then the ISO |
| `iso/font/build.sh <out-dir>` | Console fonts in every size the launcher picks from |
| `iso/packages.x86_64` | ISO packages beyond the Recovery's |
| `iso/pacman.conf` | What both images leave out of every package |
| `iso/recovery/` | Recovery additions to baseline: packages and kiosk |

- The boot splash is **[plymouth-theme-arch-os](https://github.com/murkl/plymouth-theme-arch-os)** at `PLYMOUTH_THEME_REF` in `build.sh`. `PLYMOUTH_THEME_SRC=<folder>` builds with a local one
- A patch of the stock profiles fails the build where it finds nothing to patch
- The build fails where the Recovery outgrows its partition or a file reaches GitHub's 2 GiB limit

### Console

Both images draw on the firmware framebuffer (`nomodeset`), with the console in Nord from the first frame. The interface uses color slots, filled with Nord by the palette in `build.sh`. **[➜ Nord](https://www.nordtheme.com)**

| Slot | Role | Nord |
| --- | --- | --- |
| 0 | bezel | 0 |
| 1 | red | 11 |
| 2 | green | 14 |
| 3 | yellow | 13 |
| 4 | blue | 10 |
| 5 | magenta | 15 |
| 6 | cyan | 8 |
| 7 | white | 4 |
| 8 | gray | dim |
| 9 | red+ | 11 |
| 10 | green+ | 14 |
| 11 | yellow+ | 13 |
| 12 | blue+ | accent |
| 13 | magenta+ | 15 |
| 14 | cyan+ | 7 |
| 15 | white+ | 6 |

- Gray: the interface's own dim, `#aeb5c3`, since nord3 is unreadable on nord0
- Bright blue: the accent `#45a9da`, as `console-accent` in `product.yaml` names it
- Blue: nord10 behind the row under the cursor, as `console-surface` names it, the row in white+

### Console Glyphs

A character outside the console font shows as a box. The font is Terminus Bold in the size the kernel picks for its own font, with Latin, its accents, Greek and Cyrillic.

## Workflow

1. **Branch off `main`** and name the branch after the change: `feat/wireless-settings`, `fix/helix-test`
2. **Build the ISO and install it** in a virtual machine with UEFI
3. **Open a pull request and squash merge.** The change lands as one commit under the pull request's title

- Only the title reaches `main`, not the commits inside the branch

### Title

The title is the one line `main` keeps and the release notes list. It follows **[Conventional Commits](https://www.conventionalcommits.org)**: type, colon, change. The type decides the next version.

| Title | Version |
| --- | --- |
| `fix: the Recovery finds a kernel on a separate /boot` | 2.0.0 → 2.0.1 |
| `perf: faster mirror ranking` | 2.0.0 → 2.0.1 |
| `feat: join a wireless network before the first download` | 2.0.0 → 2.1.0 |
| `feat!: one answer file per module` | 2.0.0 → 3.0.0 |
| `docs:` `refactor:` `test:` `build:` `ci:` `chore:` | None |

- A short phrase for someone who installs or repairs a machine
- The description stays empty

## Release

A version tag on an up-to-date `main` builds the images and attaches them to a draft release:

```
git tag 2.1.0 && git push origin 2.1.0
```

- The draft carries `arch-os-2.1.0-x86_64.iso` and `arch-os-2.1.0-recovery-x86_64.tar`, each with its sha256. An installed Recovery updates itself from the `.tar`
- Boot and install the draft's ISO, then publish: `gh release edit 2.1.0 --draft=false --latest`
- Every other build carries a pre-release of the next patch, such as `2.0.1-dev`. `make build VERSION=2.1.0` stamps any version
- After a failed run, run it again. Tags never move, so a fix after a release is a new version
