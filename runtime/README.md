# Arch OS Runtime

The program behind Installer and Recovery: draws the pages, asks the questions, stores the answers, runs the scripts. Pages and work are declared in YAML with bash scripts beside it, all compiled into one binary.

```
arch-os <module> [--dry-run] [--kiosk]
arch-os --version
```

| Argument | Meaning |
| --- | --- |
| `<module>` | A folder beside `runtime/` with a `module.yaml`: `installer` or `recovery` |
| `--dry-run` | Shows the run without doing it. **[➜ Dry Run](#dry-run)** |
| `--kiosk` | The machine's only program: leaving restarts it with every answer kept |

```
cargo build --release   # program with every module embedded
cargo test              # load every module as a run does, hold every catalog to every text
```

## Product

```
product.yaml        actions shared by all modules
lib.sh              the one library of every script, with every function the YAML names
locales/<code>.po   one catalog per language
<module>/           one folder per module
runtime/            this program
```

The build embeds every file above except `runtime/`, so the binary is the whole program. Name, wordmark and colors are constants of the runtime.

### `product.yaml`

```yaml
actions:
  restart:
    title: Restart
    run: restart_machine()
```

| Key | Description |
| --- | --- |
| `actions` | **Required.** Actions of every module. **[➜ Actions](#actions)** |

### `lib.sh`

The one place for script code outside the tasks. Loaded before every task and action and before everything the YAML calls. Defines functions and exports constants, computes nothing while loading.

### Functions

A key that runs shell code names a `lib.sh` function as `name()`. A missing function is refused at startup, and so is shell code inside the YAML: every line stays where a linter reads it and a failure can point to it.

These keys are `derived` of a module, `run` and `requires` of an action, `options` of `asks`, and `options`, `prefill`, `apply` and `check` of a setting. A setting's function is named after its key, such as `options_disks()` or `prefill_timezone()`, an action's after its work, such as `join_wifi()`.

## Module

| Path | Description |
| --- | --- |
| `module.yaml` | Settings, actions and tasks |
| `tasks/<task>/task.sh` | A task's work |

The folder name is the module's identity: `arch-os recovery` opens it, and it writes `recovery.conf` and `recovery.log`.

**Note:** _Each key table below lists the keys in file order, which is run order._

### `module.yaml`

```yaml
title: Installer
start: Install now
requires: [live-image, root, uefi, secure-boot-off, internet]
presets: …
settings: …
derived:
  ARCH_OS_VIRTUAL_MACHINE: value_virtual_machine()
dashboard: [start, settings, reset, wifi]
confirm: |
  Install Arch OS on {{ARCH_OS_DISK}}?

  All data on the disk is erased. An internet connection is required throughout.
tasks: …
report: Arch OS installed
errors:
  3: |
    Internet connection lost

    Reconnect and choose Install now to start over.
actions: …
```

| Key | Description |
| --- | --- |
| `title` | **Required.** Module name in the breadcrumb |
| `start` | Title of the `start` row. Default `Start` |
| `requires` | Actions checked in order after the `first` settings. The first no blocks everything with its page and is checked again every few seconds. Skipped on a dry run |
| `presets` | Profiles. **[➜ Presets](#presets)** |
| `settings` | Questions under their headings. **[➜ Settings](#settings)** |
| `derived` | Values read off the machine. **[➜ Derived Values](#derived-values)** |
| `dashboard` | **Required.** Dashboard rows in order. **[➜ Dashboard](#dashboard)** |
| `confirm` | Question after every password and before the work, opening on No. First paragraph is the headline |
| `tasks` | The work in run order. **[➜ Tasks](#tasks)** |
| `report` | Text of a finished run. First paragraph is the headline |
| `errors` | Text for each status its scripts stop with. **[➜ Stopping on Purpose](#stopping-on-purpose)** |
| `actions` | Its own actions. **[➜ Actions](#actions)** |

### Start Sequence

1. Wordmark, then language, unless the answer file holds one
2. Every setting marked `first`
3. Actions under `requires`
4. Profiles, while there are no answers yet
5. Every setting without answer, one page each, counted in the header
6. Dashboard

### Dashboard

The module's home: rows in `dashboard` order, each name once. `f` filters. The header shows Online or Offline as `check_online()` says, asked every 30 seconds and right after an action succeeds.

| Name | Row |
| --- | --- |
| `start` | The `start` row, starts the work |
| `settings` | Every answer under its group heading, each row opens its question. The interface language heads the group **Region** |
| `reset` | **Reset all answers**: deletes every answer and the answer file after a question that opens on No, then starts at the first question |
| An action | Its row where its `requires` say yes, under its `group` heading. Directly after answers ending with that group, a blank row replaces the heading. An action may not use a name above |

A blank row follows `start`, the answers and each action group. After `start`, the answer headings take its place.

`start` asks what is missing, then every password, then `confirm`, then runs the tasks: one row each, checked off when done, counted in the header. `tab` switches to the running task's title and output. Shutdown and sleep wait while tasks run. A task with `asks` or `confirm` pauses the run on its page. Every run ends on **Result**, built like the result of an action and of a failed optional task: a tick or a cross beside the headline, then task, script, command and exit code of a failure with the tool's last lines, then **Log**, which opens the log where it failed. A finished run shows `report` as headline, its duration, the action `chroot` and **Continue**. A failed run shows **Back to the dashboard** with a confirmation.

`q` or `esc` on the dashboard leaves. A page comes first: the actions `restart` and `shutdown`, then **Exit**, or **Start over** in a kiosk. During a run the same page warns that every choice stops it and leads with **Back to the run**. The run continues behind it, and a choice stops it first.

## Settings

One entry under `settings:` is one question and one environment variable. The key above a list is the dashboard heading of its rows. Lists are asked in file order.

```yaml
settings:
  Storage:
    - name: ARCH_OS_DISK
      type: list
      title: Disk
      description: The target disk. All data on it is erased.
      options: options_disks()
      pattern: '^/dev/[A-Za-z0-9_-]+$'
      error: Disk not found.
```

The type sets the widget and the keys it reads:

| `type` | Widget | Keys |
| --- | --- | --- |
| `text` | Text box | `default`, `prefill`, `pattern` |
| `bool` | Yes or No | `default` |
| `list` | List | `options`, `filter`, `default`, `prefill`, `pattern` |
| `open-list` | List plus a custom entry row | `options`, `filter`, `default`, `prefill`, `pattern` |
| `password` | Existing password, typed once | `check` |
| `new-password` | New password, typed twice | |

| Key | Description |
| --- | --- |
| `name` | **Required.** Variable a script reads. `MODULE_` and `DRY_RUN` are reserved |
| `type` | **Required.** One of the types above |
| `title` | **Required.** The question and its dashboard row |
| `description` | Purpose of the value |
| `when` | When it is asked. **[➜ Conditions](#conditions)** |
| `first` | Asked right after the language, before `requires`, with the filter open |
| `optional` | An empty answer counts. Without it the setting is asked while unanswered |
| `options` | Answers: a list, or a function printing one per line. `value<TAB>label` stores the value and shows the label |
| `filter` | Filter box: `collapsed` behind `f`, or `open` |
| `default` | Initial answer, such as `true`, `auto` or `none` |
| `prefill` | Prints a suggestion. Still asked |
| `pattern` | Regular expression the answer must match |
| `error` | Message for a wrong answer |
| `check` | Tests a `password` before accepting it |
| `apply` | Applies the answer to this machine, such as a keymap |

- `true` and `false` show as Yes and No
- `none` shows as None in a list. `none` and an empty answer show as — on the dashboard
- A password is asked right before the run, used and forgotten
- An `options` function that fails shows its error on the question
- A `list` answer is checked against its `options` function again at the start of the work, before any password. One no longer listed is asked again
- An answer from the file passes `pattern` and the list like a typed one. One that fails is asked again

### Conditions

```yaml
when:
  - ARCH_OS_DESKTOP != none
  - ARCH_OS_FLATPAK_ENABLED == true
```

`VAR == value` and `VAR != value`, one or several, all must hold. No `or`: two unrelated conditions are two rows. An undeclared name is refused at startup.

A condition on a setting that is not asked never holds, whatever answer it kept. So a condition names only the nearest setting: with the desktop declined, neither Flatpak nor what depends on Flatpak applies.

### Derived Values

```yaml
derived:
  ARCH_OS_VIRTUAL_MACHINE: value_virtual_machine()
```

A variable the function prints instead of a question: never asked, never on the dashboard, never stored. Read when the module opens and on every answer change. Conditions and placeholders name it like a setting.

### Placeholders

`{{VAR}}` is filled from the answers in every `confirm`, `report` and `errors` and in an action's `error`. An undeclared name or a password is refused at startup, and a translation that drops or adds one fails the tests.

## Presets

A profile on screen, offered once while there are no answers. A preset is a set of answers, not a mode.

```yaml
presets:
  - title: Desktop
    description: Core with GNOME, drivers, codecs and everyday apps.
    values:
      ARCH_OS_DESKTOP: gnome
```

## Tasks

An entry under `tasks:` and a folder `tasks/<task>/` with `task.sh`. File order is run order.

```yaml
tasks:
  gnome:
    title: Install GNOME
    when: ARCH_OS_DESKTOP == gnome
  graphics:
    title: Install the graphics drivers
    when: ARCH_OS_DESKTOP != none
```

| Key | Description |
| --- | --- |
| `title` | **Required.** Its row in the run |
| `when` | Every condition must hold, or it is left out |
| `asks` | A setting the run pauses for, its `options` read when the run reaches it. An empty list skips the task, one that cannot be read fails it. Never stored |
| `confirm` | Yes or no before it runs, opening on No. No skips it |
| `yes-after` | Earlier tasks: if one of them ran, `confirm` opens on Yes |
| `allow-failure` | `true`: its failure does not stop the run. The result counts these failures on the row **Failed optional tasks**: each row behind it opens the result of that task |
| `errors` | Text for each status its `task.sh` stops with. **[➜ Stopping on Purpose](#stopping-on-purpose)** |
| `texts` | `NAME: text` pairs its scripts get as variables, translated into the interface language. For text it writes into the system |

## Actions

Work outside the run: an entry under `actions:` in `module.yaml`, or in `product.yaml` for all modules. The entry declares the behavior, the `run` function only works: exit 0 is yes, any other status no.

```yaml
actions:
  wifi:
    title: Connect to Wi-Fi
    description: Connects to a Wi-Fi network.
    requires: [has_wifi_card(), no_cable()]
    inputs:
      - name: ARCH_OS_WIFI_SSID
        type: list
        title: Network
        options: options_wifi_networks()
    run: join_wifi()
    on:
      failure: [wifi-passphrase]
```

| Key | Description |
| --- | --- |
| `title` | **Required.** Its row and page heading |
| `description` | Sentence under the list while its row has the cursor. The dashboard shows none. Choosing the row is the consent, so it names what leaves the machine |
| `group` | Dashboard heading of its row |
| `requires` | `lib.sh` functions that must say yes before this one appears |
| `inputs` | Questions before it runs, one page each: settings without `first`. For this run only, never stored |
| `confirm` | Yes or no after the inputs, before the work, opening on No. For a second consent: the row agrees to a lookup, this to its result |
| `run` | **Required.** The `lib.sh` function doing the work |
| `tty` | The terminal itself is its only page |
| `error` | Meaning of a no. Under a module's `requires`, the text of its page |
| `errors` | Text for each status its function stops with. **[➜ Stopping on Purpose](#stopping-on-purpose)** |
| `report` | Its page after running. First paragraph is the headline |
| `on: failure` | On a no, the first of these available on this machine opens |

| Under | Shown |
| --- | --- |
| `requires` of the module | Nowhere: runs by itself, a check without page. Its `error` blocks everything until it says yes |
| `dashboard` | A dashboard row, at its place in the list |
| `on: failure` of an action | Its page, where that action says no |

- A row opens the inputs, `confirm`, the work and `report` in turn. A longer flow is several actions chained by `on: failure`
- `restart` and `shutdown` are the rows on the way out, `chroot` the row under a finished run
- A name that is no action is refused at startup, and so is a task without `task.sh`

## Script Environment

Every declared variable under its own name, plus:

| Variable | Description |
| --- | --- |
| `MODULE_CONF` | Answer file. A script stores an answer by appending `KEY='value'` |
| `MODULE_LOG` | Log |
| `MODULE_LANGUAGE` | Interface language, such as `de` |
| `MODULE_VERSION` | Program version |
| `DRY_RUN` | `true` on a dry run, unset otherwise |

Tasks and actions run with `lib.sh` loaded and an `ERR` trap: no shebang, no `set -e`, no error handling. Checks and setting functions run without it, their status is the answer. Each runs in its own session without terminal, unless the action has `tty: true`. Such an action gets the terminal and runs without trap and log, so only its last status counts.

- **Any non-zero status is a failure**, from a command or the script. `[ "$X" = y ] && do_it` as last line fails where the test is false. A harmless status is allowed by name: `grep x file || allow 1`
- Inside `$(…)` or `( … )` a failure ends only the subshell, and the enclosing command decides: `x=$(cmd)` fails the script at that line, `echo "$(cmd)"` continues
- **No prompts.** Every question lives in the YAML, unless the action has `tty: true`. A program prompting anyway fails at once, without terminal
- **No output for people.** stdout and stderr go to the log

A failure shows module, task or action, script and line, the `lib.sh` function holding that line, command, exit code and output. Inside a `lib.sh` function called by a task, the line is the task's.

### Stopping on Purpose

A script stops on an expected problem itself, with its own status, worded in the YAML:

```yaml
errors:
  3: |
    Internet connection lost

    Reconnect and choose Install now to start over.
```

`exit 3` stops the run with this text, first paragraph as headline. Every other failure has the headline **Failed**.

- Tasks and actions declare them for their own work, the module for all its scripts. The unit's own text wins
- Status 1 to 125: bash reserves 126 and up for commands it cannot run or find, and for signals
- Only `exit` counts, in the script or a function it calls. A failed command, a `return` status, the last line's status and an `exit` inside `$(…)` or `( … )` count as a broken script, whatever the status
- A status without text is a failure like any other
- The text of an `allow-failure` task shows behind **Failed optional tasks**
- An action stopped this way opens nothing under `on: failure`

### Dry Run

`--dry-run` shows a run without doing it. No task or action starts, and `requires` are skipped. Setting functions still run, with `DRY_RUN=true`.

## Files

In the start directory:

| File | Description |
| --- | --- |
| `<module>.conf` | Every answer as `KEY='value'`, under its group with its title as comment, interface language first. Editable by hand. No password, no derived value, no task or action answer |
| `<module>.log` | Run progress and all script output, timestamped in the machine's time zone. The log of the previous run stays as `<module>.log.old` |

## Translations

The English text is the key, and the first page is never translated. **[➜ Translating](../docs/CONTRIBUTING.md#translating)**

## Console

A 16-color terminal, such as the console (`TERM=linux`), shows every color in the slot of its hue, the accent in bright blue and the row under the cursor in white on blue. Lines and marks switch to what a console font holds. **[➜ Console Glyphs](../docs/CONTRIBUTING.md#console-glyphs)**
