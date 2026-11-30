# The only task runner. CI runs the same targets.
#
#   runtime/target/release/arch-os             build: the runtime with every module embedded
#   dist/arch-os-$VERSION-recovery/            image: recovery.efi, recovery.img
#   dist/arch-os-$VERSION-recovery-x86_64.tar  image: the Recovery folder as one file
#   dist/arch-os-$VERSION-x86_64.iso           image: the ISO

SHELL       := bash
.SHELLFLAGS := -eu -o pipefail -c
.DELETE_ON_ERROR:

# ////////////////////////////////////////////////////////////////////////////
# THE PROGRAM | Runtime with embedded product
# ////////////////////////////////////////////////////////////////////////////

RUNTIME := runtime
BIN     := $(RUNTIME)/target/release/arch-os

# Set by a release. Without it, build.rs names a pre-release of the next patch.
VERSION ?=

# The builder's cargo folder, named by the crates' panic locations. The program
# names it cargo/, since a published image carries no path of its builder.
CARGO_HOME ?= $(HOME)/.cargo

# Module and arguments for `make run`.
MODULE ?= installer
ARGS   ?=

# ////////////////////////////////////////////////////////////////////////////
# THE IMAGES | Patched stock archiso profiles
# ////////////////////////////////////////////////////////////////////////////

DIST_DIR := dist

# Scripts, not targets, each taking its input as an argument.
ISO_DIR    := iso
ISO_BUILD  := $(ISO_DIR)/build.sh
ISO_SMOKE  := $(ISO_DIR)/test/smoke.sh
ISO_E2E    := $(ISO_DIR)/test/e2e.sh
ISO_GLYPHS := $(ISO_DIR)/font/glyphs.sh
ISO_FONT   := $(ISO_DIR)/font/build.sh

# `make e2e` installs core or desktop.
START ?= core

# The newest images, expanded on use, so `make iso && make smoke` needs no
# argument.
ISO      ?= $(shell ls -t $(DIST_DIR)/*.iso 2>/dev/null | head -1)
RECOVERY ?= $(shell ls -td $(DIST_DIR)/*-recovery 2>/dev/null | head -1)

# ////////////////////////////////////////////////////////////////////////////
# THE SCRIPTS | Grouped by dialect
# ////////////////////////////////////////////////////////////////////////////

# Bash: image build, boot tests and the images' own scripts.
ISO_SCRIPTS := $(ISO_BUILD) $(ISO_SMOKE) $(ISO_E2E) $(ISO_GLYPHS) $(ISO_FONT) $(wildcard $(ISO_DIR)/airootfs/usr/local/bin/* $(ISO_DIR)/recovery/airootfs/usr/local/bin/*)

# Every folder with a module.yaml, as the build embeds them.
MODULES := $(patsubst %/module.yaml,%,$(wildcard */module.yaml))

LIBRARY        := lib.sh
MODULE_SCRIPTS = $(LIBRARY) $(shell find $(MODULES) -name '*.sh')
MODULE_YAML    = product.yaml $(shell find $(MODULES) -name '*.yaml')

# Tasks of the modules whose run becomes a script, by its key.
SCRIPT_TASKS = $(wildcard $(addsuffix /tasks/*/task.sh,$(patsubst %/module.yaml,%,$(shell grep -l '^script:' $(addsuffix /module.yaml,$(MODULES))))))

# Shell files a module ships into a home, found by file name. zsh gets zsh -n,
# since shellcheck has no zsh.
MODULE_SHELL = $(wildcard $(addsuffix /tasks/*/data/bashrc,$(MODULES)) $(addsuffix /tasks/*/data/aliases,$(MODULES)))
MODULE_ZSH   = $(wildcard $(addsuffix /tasks/*/data/zshrc,$(MODULES)))

# Listed by name, since it has no extension.
MODULE_PROGRAMS := installer/tasks/housekeeping/data/smartd-notify

MODULE_DESKTOP = $(shell find $(MODULES) -name '*.desktop')

# Everything that can reach the console. fastfetch's config targets a graphical
# terminal.
MODULE_TEXT = product.yaml $(wildcard locales/*.po) $(LIBRARY) $(shell find $(MODULES) -type f ! -name fastfetch.jsonc)

# Each module's check of its data/, and a task's check of a program it ships.
DATA_CHECKS = $(wildcard $(addsuffix /data/check.sh,$(MODULES)) $(addsuffix /tasks/*/check.sh,$(MODULES)))

LIBRARY_CHECK := lib.check.sh

# A task's check of its zshrc, run in zsh.
ZSH_CHECKS = $(wildcard $(addsuffix /tasks/*/check.zsh,$(MODULES)))

# ////////////////////////////////////////////////////////////////////////////
# THE PACKAGES | What the targets call, beyond git and make
# ////////////////////////////////////////////////////////////////////////////

# `make check`. gjs and libadwaita for the Recovery app's dialog.
CHECK_PACKAGES := rust shellcheck shfmt zsh yamllint actionlint zizmor gettext diffutils gitleaks jq kbd \
	terminus-font tzdata xkeyboard-config gjs libadwaita desktop-file-utils

# `make build image smoke e2e`. shellcheck for installer.sh in e2e.sh.
IMAGE_PACKAGES := rust archiso systemd-ukify diffutils kbd terminus-font qemu-base edk2-ovmf tesseract \
	tesseract-data-eng openssh shellcheck

# ////////////////////////////////////////////////////////////////////////////
# HOUSEKEEPING
# ////////////////////////////////////////////////////////////////////////////

# Build output outside cargo's target folder.
BUILD_OUTPUT := $(DIST_DIR) $(ISO_DIR)/archiso $(ISO_DIR)/download

# Empty as root, as in CI.
SUDO := $(shell [ "$$(id -u)" -eq 0 ] || echo sudo)

.PHONY: all deps-check deps-image build run image iso smoke smoke-iso smoke-recovery e2e screenshots banner check fmt fmt-check lint test \
	secrets-check library-check data-check zsh-check glyphs-check github clean

all: build

# CI installs them after the checkout, which needs git and make.
deps-check:
	$(SUDO) pacman -S --needed --noconfirm $(CHECK_PACKAGES)

deps-image:
	$(SUDO) pacman -S --needed --noconfirm $(IMAGE_PACKAGES)

build:
	cd $(RUNTIME) && $(if $(VERSION),ARCH_OS_VERSION=$(VERSION)) \
		RUSTFLAGS="$${RUSTFLAGS:-} --remap-path-prefix=$(CARGO_HOME)=cargo" cargo build --release --locked

# Runs from source in runtime/target/run, which holds answers and log:
# `make run MODULE=recovery ARGS=--dry-run`
run:
	mkdir -p $(RUNTIME)/target/run
	cd $(RUNTIME)/target/run && cargo run --manifest-path ../../Cargo.toml -- $(MODULE) $(ARGS)

image:
	$(ISO_BUILD) $(BIN) $(DIST_DIR)

# .WAIT, since the images embed the program.
iso: build .WAIT image

# Boots both images at once until the interface shows, each with its output in
# one piece. Frames land in dist/.
smoke:
	@$(MAKE) --no-print-directory -j2 --output-sync=target smoke-iso smoke-recovery

smoke-iso:
	$(ISO_SMOKE) $(ISO)

smoke-recovery:
	$(ISO_SMOKE) $(RECOVERY)

# Installs the newest ISO through its interface: docs/CONTRIBUTING.md#boot-tests. Logs land in
# dist/e2e/.
e2e:
	$(ISO_E2E) $(ISO) $(START)

# By hand after a visible change: docs/CONTRIBUTING.md. The pictures leave the
# version out, so they hold for every release.
screenshots: build
	python3 docs/screenshots.py --product $(BIN)

# From two screenshots and the README's tagline, the paragraph under the banner
# without bold, so banner and README stay in sync. murkl/workflows, checked out
# next to this project, renders it.
banner:
	@tagline="$$(awk '/src="banner\.png"/ { found = 1; next } found && NF { print; exit }' docs/README.md | \
		sed -n 's:^<p>\(.*\)</p>$$:\1:p' | sed 's:</\{0,1\}b>::g')"; \
	[ -n "$$tagline" ] || { echo "docs/README.md: no <p> tagline under the banner" >&2; exit 1; }; \
	python3 ../workflows/banner/banner.py --product product.yaml --logo docs/logo.svg --cell 9 --tagline "$$tagline" \
		--card docs/screenshots/installer.png --card docs/screenshots/installing.png

# ////////////////////////////////////////////////////////////////////////////
# CHECKS | Required before commit
# ////////////////////////////////////////////////////////////////////////////

# Cheapest and loudest first. CI runs exactly this.
check: secrets-check fmt-check lint test library-check data-check zsh-check glyphs-check

secrets-check:
	gitleaks dir . --redact --no-banner

fmt:
	cd $(RUNTIME) && cargo fmt
	shfmt -w $(ISO_SCRIPTS) $(MODULE_PROGRAMS) $(MODULE_SCRIPTS) $(MODULE_SHELL) $(LIBRARY_CHECK)

fmt-check:
	cd $(RUNTIME) && cargo fmt --check
	shfmt -d $(ISO_SCRIPTS) $(MODULE_PROGRAMS) $(MODULE_SCRIPTS) $(MODULE_SHELL) $(LIBRARY_CHECK)

# Module scripts as the runtime runs them: bash, with lib.sh in scope.
lint:
	cd $(RUNTIME) && cargo clippy --all-targets --locked -- -D warnings
	shellcheck -x -P SCRIPTDIR -S style $(ISO_SCRIPTS) $(MODULE_PROGRAMS)
	shellcheck -x -S style $(MODULE_SCRIPTS) $(LIBRARY_CHECK)
	shellcheck -s bash -S style -e SC1091 $(MODULE_SHELL)
	for file in $(MODULE_ZSH) $(ZSH_CHECKS); do zsh -n "$$file"; done
	yamllint -s .
	actionlint
	zizmor --offline --persona auditor .github
	msgfmt --check-format -o /dev/null $(wildcard locales/*.po)
	@out="$$(desktop-file-validate $(MODULE_DESKTOP) 2>&1)" && [ -z "$$out" ] \
		|| { printf '%s\n' "$$out" >&2; echo "desktop-file-validate exits 0 on a warning, so any output fails" >&2; exit 1; }
	@! grep -nE 'arch-chroot [^|&;]*[[:space:]](command|type|hash|source|alias)[[:space:]]' \
		$(MODULE_SCRIPTS) $(MODULE_YAML) \
		|| { echo "a shell builtin cannot run through arch-chroot, see has_command" >&2; exit 1; }
	@! grep -nE '^[[:space:]]*\}[[:space:]]*>>?[[:space:]]*"\$$\{MNT\}' $(MODULE_SCRIPTS) \
		|| { echo "a file written into the new system is a template beside its task, placed with render" >&2; exit 1; }
	@! grep -nE '^[[:space:]]*![[:space:]]' $(MODULE_SCRIPTS) \
		|| { echo "a command inverted with ! never triggers the ERR trap, use an if that exits" >&2; exit 1; }
	@! grep -nE 'render [^|]*>|>>?[[:space:]]*"\$$(\{?MNT|\{home\}|\(user_home\))' $(SCRIPT_TASKS) \
		|| { echo "a file written into the new system goes through write_file, which its script records" >&2; exit 1; }

# Loads the product as a run does and checks every catalog against every text.
test:
	cd $(RUNTIME) && cargo test --locked

# A character outside the console font shows as a box. A debug build of the
# program lists the same glyphs, without the release's LTO.
glyphs-check:
	cd $(RUNTIME) && cargo build --locked
	@$(ISO_GLYPHS) $(RUNTIME)/target/debug/arch-os $(MODULE_TEXT)

# Each name a module passes to another program, against that program's list. A
# wrong keymap, font or time zone is ignored silently, a dropped package fails.
data-check:
	@for check in $(DATA_CHECKS); do $$check || exit 1; done

library-check:
	@./$(LIBRARY_CHECK)

zsh-check:
	@for check in $(ZSH_CHECKS); do zsh "$$check" "$$(dirname "$$check")/data/zshrc" || exit 1; done

# Applies .github/settings/ with murkl/workflows checked out next to this project.
# Run by hand as admin, since a workflow must not change its own rules.
github:
	../workflows/settings/settings.sh

# mkarchiso writes as root. Plain rm first, so a normal clean needs no password.
clean:
	cd $(RUNTIME) && cargo clean
	rm -rf $(BUILD_OUTPUT) || $(SUDO) rm -rf $(BUILD_OUTPUT)
