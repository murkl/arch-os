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
| `make test` | Checks the program, the modules and the translations |
| `make build` | Builds the program with the modules and `po/` embedded |
| `make package` | Builds the program, then the Recovery image and the ISO in `dist/` |
| `make clean` | Removes every build output |

**Note:** _Pull requests run `make lint` and `make test`. Build the ISO and install it in a virtual machine with UEFI before a merge._

### Layout

| Path | Holds |
| --- | --- |
| **[installer](../installer)** | Packages, tasks, questions |
| **[recovery](../recovery)** | Repair |
| **[po](../po)** | Texts for the translators and the translations |
| **[runtime](../runtime)** | The interface in Rust, with the modules and `po/` embedded |
| **[images](../images)** | ISO and Recovery image. **[➜ Images](#images)** |

`installer/` and `recovery/` are modules, each with its declaration in `installer.yaml` and its functions in `installer.sh`, named after the folder: `arch-os installer` opens it and writes `installer.conf` and `installer.log` in the start directory. Its work is one script `tasks/<id>.sh` per task, and `data/` holds the longer files they copy.

### Extending

| Addition | How |
| --- | --- |
| Option | Add a row under `settings:`, its list or suggestion as a function in the module's script. Give dependent tasks `when:`, in the Installer also name it in `check_answers` and `tasks` of `installer.sh` |
| Task | Add an entry under `tasks:`, at its place in the run, and `tasks/<id>.sh`, in the Installer also a line in `tasks` of `installer.sh`. **[➜ Scripts](#scripts)** |
| Check or row | Add an entry under `actions:` with its function in the module's script and name it under the module's `requires:` or `dashboard:`. Name an action of both modules in both |
| Profile | Add an entry under `presets:` |
| Language | **[➜ Adding a Language](#adding-a-language)** |

## Modules

`installer.yaml` and `recovery.yaml` declare the pages and the order of the work. A key that runs shell code names a function of the module's script as `name()`. A missing function, task script, action or variable is refused at startup.

| Key | Description |
| --- | --- |
| `title` | **Required.** Name in the path |
| `start` | **Required.** Title of the row that starts the work |
| `requires` | Actions that must say yes before anything else. Skipped on a dry run |
| `presets` | Profiles, offered while there are no answers. Each has `title` and `description` and fills in `values` |
| `settings` | Questions under their dashboard headings. **[➜ Settings](#settings)** |
| `derived` | Variables read off the machine by a function, never asked or stored |
| `dashboard` | **Required.** Rows in order: `start`, `settings`, `reset` or an action |
| `confirm` | Question before the work, opening on No |
| `tasks` | The work in run order. **[➜ Tasks](#tasks)** |
| `report` | Headline of a finished run |
| `errors` | Text for each status its scripts stop with. **[➜ Errors](#errors)** |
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
| `first` | Asked right after the language, before `requires` |
| `optional` | An empty answer counts |
| `options` | A list, or a function printing one per line. `value<TAB>label` stores the value and shows the label |
| `filter` | Filter box: `collapsed` behind `f`, or `open` |
| `default` | Initial answer |
| `prefill` | Function printing a suggestion. Still asked |
| `pattern` | Regular expression the answer must match |
| `error` | Message for a wrong answer |
| `check` | Function testing a `password` before it is accepted |
| `apply` | Function applying the answer to this machine |

- A condition on a setting that is not asked never holds, so it names only the nearest one
- A password is asked right before the run and never stored
- `none` shows as None in a list and as — on the dashboard

### Tasks

| Key | Description |
| --- | --- |
| `title` | **Required.** Its row in the run |
| `when` | Conditions as for a setting. Left out where one does not hold |
| `asks` | A setting the run pauses for. An empty list skips the task |
| `confirm` | Yes or no before it runs, opening on No. No skips it |
| `yes-after` | Earlier tasks: where one of them ran, `confirm` opens on Yes |
| `allow-failure` | Its failure does not stop the run and shows behind **Failed optional tasks** |
| `errors` | Text for each status its script stops with |
| `texts` | `NAME: text` pairs its script gets as variables, translated |

### Actions

| Key | Description |
| --- | --- |
| `title` | **Required.** Its row and page heading |
| `description` | Sentence under the list while its row has the cursor |
| `group` | Dashboard heading of its row |
| `requires` | Functions that must say yes before its row appears |
| `inputs` | Settings asked before it runs, never stored |
| `confirm` | Yes or no after the inputs, opening on No |
| `run` | **Required.** The function doing the work. Exit 0 is yes |
| `tty` | The function gets the terminal itself |
| `error` | Meaning of a no |
| `errors` | Text for each status its function stops with |
| `report` | Its page after running |
| `on-failure` | Actions opened on a no, the first one available |

`restart` and `shutdown` are the rows on the way out, `chroot` the row under a finished run.

## Scripts

Tasks and actions are bash with the module's script loaded and an `ERR` trap: no shebang, no `set -e`, no error handling. Every answer is a variable, plus:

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
- `installer.sh` and `recovery.sh` define functions and constants and compute nothing while loading
- What both modules need stands in both, word for word. `make test` compares the copies
- The run in `installer.yaml` and in `installer.sh` is the same. `make test` compares them

### By Hand

`installer.sh` runs without the program, on the answers of an `installer.conf` in the start directory.

| Command | Does |
| --- | --- |
| `installer.sh` | Installs Arch OS, asks for passwords missing in `ARCH_OS_PASSWORD` and `ARCH_OS_DISK_PASSWORD` |
| `installer.sh --plan` | Prints the tasks of the run, starts nothing |
| `installer.sh --task <id>` | Runs one task |

### Files

- A file goes into the drop-in directory of its program where one exists
- A short file is a heredoc in its task. A script or a long file lies in `data/` and is copied with `install`
- `boot_entries` and `boot_preset` write the boot files, in both modules

### Errors

A script stops on an expected problem with `exit` and a status worded under `errors:`. The task's own text wins over the module's. Every other failure shows task, script, line, command and output under the headline **Failed**.

| Status | Meaning |
| --- | --- |
| `3` | No internet |
| `4` | GitHub unreachable |
| `5` | AUR unreachable |
| `10` to `125` | Defined by the task or action that uses it |

### Dry Run

`--dry-run` shows a run without doing it. No task or action starts. Functions behind lists and suggestions still run, with `DRY_RUN=true`.

## Translating

**The English sentence is the key.** `po/arch-os.pot` holds every text on screen, and each language has one catalog, `po/<code>.po`. A text without a translation or marked as `fuzzy` shows in English. A language appears once 80% of its texts are translated, so an unfinished catalog can be merged.

- `make test` fails until `make pot` has collected every text. A reworded text shows in English until the catalog follows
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

`images/build.sh` builds the Recovery image from Arch's `baseline` profile, then the ISO from `releng`, around the built program. Images carry the version the program reports. The ISO label is `ARCH_OS_` and that version, such as `ARCH_OS_2_1_0`.

| Path | Does |
| --- | --- |
| `images/build.sh <arch-os> <dist-dir>` | Builds the Recovery image, then the ISO |
| `images/iso/` | Starts the program and shows the boot message on both images, holds their `pacman.conf` and the ISO packages beyond the Recovery's |
| `images/recovery/` | Adds packages, kiosk and its own boot message to baseline for the Recovery |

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
- Bright blue: the accent `#45a9da`
- Blue: nord10 behind the row under the cursor, the row in white+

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

Push a version tag on an up-to-date `main` to build the images and attach them to a draft release:

```
git tag 2.1.0 && git push origin 2.1.0
```

- The draft carries `arch-os-2.1.0-x86_64.iso` and `arch-os-2.1.0-recovery-x86_64.tar`, each with its sha256. An installed Recovery updates itself from the `.tar`
- Boot and install the draft's ISO, then publish: `gh release edit 2.1.0 --draft=false --latest`
- Every other build carries a pre-release of the next patch, such as `2.0.1-dev`. `make package VERSION=2.1.0` stamps any version
- After a failed run, run it again. Tags never move, so a fix after a release is a new version
