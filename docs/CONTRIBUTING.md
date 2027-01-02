# Contributing

`main` is the only long-lived branch. Every change returns to it as one squash commit. A release is a version tag.

## Development

Install git and make:

```
sudo pacman -S --needed git make
```

| Command | Does |
| --- | --- |
| `make deps` | Installs the packages of the targets below |
| `make run` | Runs the Installer from source |
| `make run MODULE=recovery` | Runs the Recovery from source |
| `make run ARGS=--dry-run` | Runs without touching the machine |
| `make lint` | Checks formatting, clippy, shellcheck and msgfmt |
| `make pot` | Collects the texts for the translators in `po/arch-os.pot` |
| `make test` | Checks the program, both modules and the translations |
| `make build` | Builds the program |
| `make package` | Builds the program, then the Recovery image and the ISO in `dist/` |
| `make clean` | Removes every build output |

**Note:** _Pull requests run `make lint` and `make test`._

### Layout

| Path | Holds |
| --- | --- |
| **[installer](../installer)** | Module: questions, packages, tasks |
| **[recovery](../recovery)** | Module: questions, repair, tasks |
| **[runtime](../runtime)** | The program in Rust with both modules and `po/` embedded, and `lib.sh`, the functions both modules share |
| **[po](../po)** | Texts for the translators and the translations |
| **[iso](../iso)**, **[recovery/image](../recovery/image)** | ISO and Recovery image. **[➜ Images](#images)** |

`arch-os installer` and `arch-os recovery` open a module of the same program. Each writes its answers and log in the start directory, such as `installer.conf` and `installer.log`.

### Extending

| Addition | How |
| --- | --- |
| Option | Add a row under `settings:` or `more:` of the module's yaml, its list or suggestion as a function in the module's script. Name it in `validate_properties` and `exec_tasks` there |
| Task | Add `<module>/tasks/<id>.sh` and a line in `exec_tasks` of the module's script, at its place in the run. **[➜ Scripts](#scripts)** |
| Dashboard row | Add an entry under `actions:` of the module's yaml with its function in the script and name it under `dashboard:` |
| Profile | Add an entry under `presets:` of `installer.yaml` |
| Language | **[➜ Adding a Language](#adding-a-language)** |

## Modules

`<module>.yaml` declares the questions and the pages, `<module>.sh` the order of the work. A key that runs shell code names a function of that script or of `runtime/lib.sh` as `name()`. A missing function, action or variable is refused at startup.

| Key | Description |
| --- | --- |
| `title` | **Required.** Name in the path |
| `start` | **Required.** Title of the row that starts the work |
| `presets` | Profiles, offered while there are no answers. Each has `title` and `description` and fills in `values` |
| `settings` | Questions under their dashboard headings. **[➜ Settings](#settings)** |
| `more` | The same, one page further under **More settings** |
| `dashboard` | **Required.** Rows in order: `start`, `settings`, `more`, `reset` or an action |
| `confirm` | Question before the work, opening on No |
| `tasks` | Texts for the tasks of the script. **[➜ Tasks](#tasks)** |
| `report` | Headline of a finished run |
| `errors` | Text for each status every task may stop with. **[➜ Errors](#errors)** |
| `actions` | Work outside the run. **[➜ Actions](#actions)** |

The first paragraph of `confirm`, `report` and `errors` is the headline. `{{VAR}}` in them is filled from the answers.

### Settings

A setting is one question and one environment variable. Settings are asked in file order.

| Key | Description |
| --- | --- |
| `name` | **Required.** Variable a script reads. `MODULE_` and `DRY_RUN` are reserved |
| `type` | **Required.** `text`, `bool`, `list`, `open-list` with a row for an own entry, `password` typed once, `new-password` typed twice |
| `title` | **Required.** The question and its dashboard row |
| `description` | Purpose of the value |
| `when` | `VAR == value` or `VAR != value`, several joined by `and` |
| `first` | Asked right after the language |
| `transient` | Asked before every run, never stored |
| `requires` | Functions that must say yes for it to be asked before a run or an action |
| `optional` | An empty answer counts |
| `options` | A map of values and names, or a function printing one per line. `value<TAB>label` stores the value and shows the label |
| `filter` | Filter box: `collapsed` behind `f`, or `open` |
| `default` | Initial answer |
| `prefill` | Function printing a suggestion. Still asked |
| `pattern` | Regular expression the answer must match |
| `error` | Message for a wrong answer |
| `apply` | Function applying the answer to this machine |
| `check` | Function testing a password before it is accepted |

- A condition on a setting that is not asked never holds, so it names only the nearest one
- A password is always transient
- A transient list that cannot be read ends the start with the text of its status. **[➜ Errors](#errors)**
- `none` shows as None in a list and as — on the dashboard

### Tasks

| Key | Description |
| --- | --- |
| `errors` | Text for each status its script stops with |
| `texts` | `NAME: text` pairs its script gets as variables, translated |

`exec_tasks` in the script holds the run, one line with ID and title per task: `task` stops the run on a failure, `optional` goes on and shows it behind **Failed optional tasks**. Conditions are an `if` around them.

### Actions

| Key | Description |
| --- | --- |
| `title` | **Required.** Its row and page heading |
| `description` | Sentence under the list while its row has the cursor |
| `group` | Dashboard heading of its row |
| `requires` | Functions that must say yes before its row appears |
| `inputs` | Settings asked before it runs, never stored |
| `confirm` | Question before it runs, opening on No |
| `run` | **Required.** The function doing the work. Exit 0 is yes |
| `tty` | The function gets the terminal itself |
| `report` | Headline after success |
| `error` | Headline of any other failure, instead of **Failed** |
| `errors` | Text for each status its function stops with |
| `on-failure` | Actions opened on a no, the first one available |

`restart` and `shutdown` are the rows on the way out, `chroot` the row under a finished run.

### Scripts

Tasks and actions are bash with the module's script and `runtime/lib.sh` loaded and an `ERR` trap: no shebang, no `set -e`, no error handling. Every answer is a variable, plus:

| Variable | Description |
| --- | --- |
| `MODULE_CONF` | Answer file |
| `MODULE_LOG` | Log |
| `MODULE_LANGUAGE` | Interface language, such as `de` |
| `MODULE_VERSION` | Program version |
| `DRY_RUN` | `true` on a dry run, unset otherwise |

- Any non-zero status is a failure, also of the last line. Allow a harmless one by name: `grep x file || allow 1`
- Inside `$(…)` a failure ends only the subshell. `x=$(cmd)` fails the script, `echo "$(cmd)"` does not
- A command inverted with `!` never triggers the trap. An `if` that exits does
- A shell builtin such as `command` cannot run through `arch-chroot`, `test -x` finds a program instead
- No prompt without `tty`. All output goes to the log
- A password goes through stdin, never onto a command line
- Loaded by the interface, the script only defines functions and constants
- A file goes into the drop-in directory of its program where one exists
- A function starts with its group where one fits: `exec_`, `properties_`, `validate_`, `select_`, `options_`, `prefill_`, `apply_`, `process_`, `chroot_`, `trap_`
- `log_info` tells progress, `log_warn` a problem the task survives, `log_fail` the reason it ends
- A short file is a block of `echo` lines in its task, `{ … } >file`. A script or a long file lies in `installer/data/` and is copied with `install`: `data/shell/` and `data/editor/` go into the homes, `data/recovery/` and `data/system/` into the rest of the system. The modules themselves read the tables `data/languages` and `data/countries`

### By Hand

Each script runs without the program, on the answers of its `<module>.conf` in the start directory. Missing passwords are asked.

| Command | Does |
| --- | --- |
| `installer.sh` | Installs Arch OS. Passwords: `ARCH_OS_PASSWORD`, `ARCH_OS_DISK_PASSWORD` |
| `recovery.sh` | Repairs the system. Password: `ARCH_OS_RECOVERY_PASSWORD`. Needs `ARCH_OS_RECOVERY_SNAPSHOT`, a number like `2` or `none`, and `ARCH_OS_RECOVERY_BOOT`, `true` or `false` |
| `<module>.sh --plan` | Prints the tasks of the run, starts nothing |
| `<module>.sh --task <id>` | Runs one task |

### Errors

A script stops on an expected problem with `exit` and a status worded under `errors:`. The task's own text wins over the general one. Every other failure shows task, script, line, command and output under the headline **Failed**.

| Status | Meaning |
| --- | --- |
| `3` | No internet |
| `4` | GitHub unreachable |
| `5` | AUR unreachable |
| `6` | No Arch OS on the disk |
| `7` | Subvolumes of another release |
| `10` to `125` | Defined by the task or action that uses it |

### Dry Run

`--dry-run` shows a run without doing it. No task or action starts. Functions behind lists and suggestions still run, with `DRY_RUN=true`.

## Translating

**The English sentence is the key.** `po/arch-os.pot` holds every text on screen, and each language has one catalog, `po/<code>.po`. A text without a translation or marked as `fuzzy` shows in English. A language appears once 80% of its texts are translated, so an unfinished catalog can be merged.

- `make test` fails until `make pot` has collected every text. A reworded text shows in English until the catalog follows
- Merge Weblate's open pull request before changing a text, then edit only `po/arch-os.pot` and `po/de.po`. Weblate updates the other catalogs
- A placeholder such as `{{ARCH_OS_DISK}}` stays as it is. Blank lines between paragraphs stay too
- A text of several paragraphs is one entry: `msgid ""`, then one line per paragraph, with `\n` as in the file

### Adding a Language

Add it on **[➜ Weblate](https://hosted.weblate.org/engage/arch-os/)** and translate there. Weblate opens the pull request.

To work without Weblate, copy the template:

```
cp po/arch-os.pot po/fr.po
```

Enter the code under `Language`, translate every `msgstr` and open a pull request. `msgid "English"` gets the language's own name, such as `Français`.

**Note:** _The console draws only Latin with accents, Greek and Cyrillic. Open an issue before starting on another script. **[➜ Console Glyphs](#console-glyphs)**_

## Images

Each folder is an **[archiso profile](https://gitlab.archlinux.org/archlinux/archiso/-/blob/master/docs/README.profile.rst)**. `make package` adds the program and the boot splash, and the Recovery image to the ISO. Images carry the version the program reports. The ISO label is `ARCH_OS_` and that version, such as `ARCH_OS_2_1_0`.

| Path | Holds |
| --- | --- |
| `iso/` | The ISO, based on archiso's `releng` |
| `recovery/image/` | The Recovery image, based on archiso's `baseline` |
| `packages.x86_64`, `pacman.conf` | Packages, and which of their files stay out |
| `airootfs/` | Files, lying as `/` in the image |
| `profiledef.sh` | Name, compression and file permissions |
| `iso/efiboot/`, `recovery/image/cmdline` | Boot menu and kernel parameters |

- Starter, boot message hook, `awake.conf`, `plymouthd.conf`, watchdog, console palette and the `NoExtract` lines stand in both folders. Change both
- The boot splash is **[plymouth-theme-arch-os](https://github.com/murkl/plymouth-theme-arch-os)** at `PLYMOUTH_THEME_REF` in the `Makefile`. `make package PLYMOUTH_THEME_SRC=<folder>` builds with a local one

### Console

Both images draw on the firmware framebuffer (`nomodeset`), with the console in Nord from the first frame. The interface uses color slots, filled with Nord by `vt.default_*` in the kernel parameters. **[➜ Nord](https://www.nordtheme.com)**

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
- Bright blue: the accent `#45a9da`
- Blue: nord10 behind the row under the cursor, the row in white+

### Console Glyphs

A character outside the console font shows as a box. The font is Terminus Bold in the size the kernel picks for its own font, with Latin, its accents, Greek and Cyrillic.

## Workflow

1. **Branch off `main`** and name the branch after the change: `feat/wireless-settings`, `fix/helix-test`
2. **Build the ISO and install it** in a virtual machine with UEFI
3. **Open a pull request and squash merge.** The change lands as one commit under the pull request's title

### Title

The title follows **[Conventional Commits](https://www.conventionalcommits.org)** and appears in the release notes. Its type decides the next version.

| Title | Version |
| --- | --- |
| `fix: the Recovery finds a kernel on a separate /boot` | 2.0.0 → 2.0.1 |
| `perf: faster mirror ranking` | 2.0.0 → 2.0.1 |
| `feat: join a wireless network before the first download` | 2.0.0 → 2.1.0 |
| `feat!: one answer file per program` | 2.0.0 → 3.0.0 |
| `docs:` `refactor:` `test:` `build:` `ci:` `chore:` | None |

- A short phrase for someone who installs or repairs a machine
- The description stays empty

## Release

Push a version tag on an up-to-date `main` to build the images and attach them to a draft release:

```
git tag 2.1.0 && git push origin 2.1.0
```

- The draft carries `arch-os-2.1.0-x86_64.iso` and `arch-os-2.1.0-recovery-x86_64.tar`, each with its sha256. An installed Recovery updates itself from the `.tar`
- Boot and install the draft's ISO, then publish: `gh release edit 2.1.0 --draft=false --latest`
- Every other build carries a pre-release of the next patch, such as `2.0.1-dev`. `make package VERSION=2.1.0` stamps any version
- After a failed run, run it again. Tags never move, so a fix after a release is a new version
