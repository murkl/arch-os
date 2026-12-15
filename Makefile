# The only task runner. The release runs the same targets.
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
ISO_DIR   := iso
ISO_BUILD := $(ISO_DIR)/build.sh
ISO_FONT  := $(ISO_DIR)/font/build.sh

# ////////////////////////////////////////////////////////////////////////////
# THE SCRIPTS | Grouped by dialect
# ////////////////////////////////////////////////////////////////////////////

# Bash: image build and the images' own scripts.
ISO_SCRIPTS := $(ISO_BUILD) $(ISO_FONT) $(wildcard $(ISO_DIR)/airootfs/usr/local/bin/* $(ISO_DIR)/recovery/airootfs/usr/local/bin/*)

# Every folder with a module.yaml, as the build embeds them.
MODULES := $(patsubst %/module.yaml,%,$(wildcard */module.yaml))

LIBRARY        := lib.sh
MODULE_SCRIPTS = $(LIBRARY) $(shell find $(MODULES) -name '*.sh')

# Shell files a module ships into a home, found by file name.
MODULE_SHELL = $(wildcard $(addsuffix /tasks/*/data/bashrc,$(MODULES)) $(addsuffix /tasks/*/data/aliases,$(MODULES)))

# Listed by name, since it has no extension.
MODULE_PROGRAMS := installer/tasks/housekeeping/data/smartd-notify

# ////////////////////////////////////////////////////////////////////////////
# THE PACKAGES | What the targets call, beyond git and make
# ////////////////////////////////////////////////////////////////////////////

PACKAGES := rust archiso systemd-ukify diffutils kbd terminus-font shellcheck shfmt

# ////////////////////////////////////////////////////////////////////////////
# HOUSEKEEPING
# ////////////////////////////////////////////////////////////////////////////

# Build output outside cargo's target folder.
BUILD_OUTPUT := $(DIST_DIR) $(ISO_DIR)/archiso $(ISO_DIR)/download

# Empty as root, as in the release.
SUDO := $(shell [ "$$(id -u)" -eq 0 ] || echo sudo)

.PHONY: all deps build run image iso fmt lint test clean

all: build

# The release installs them after the checkout, which needs git and make.
deps:
	$(SUDO) pacman -S --needed --noconfirm $(PACKAGES)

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

# ////////////////////////////////////////////////////////////////////////////
# CHECKS
# ////////////////////////////////////////////////////////////////////////////

fmt:
	cd $(RUNTIME) && cargo fmt
	shfmt -w $(ISO_SCRIPTS) $(MODULE_PROGRAMS) $(MODULE_SCRIPTS) $(MODULE_SHELL)

# Module scripts as the runtime runs them: bash, with lib.sh in scope.
lint:
	cd $(RUNTIME) && cargo clippy --all-targets --locked -- -D warnings
	shellcheck -x -P SCRIPTDIR -S style $(ISO_SCRIPTS) $(MODULE_PROGRAMS)
	shellcheck -x -S style $(MODULE_SCRIPTS)
	shellcheck -s bash -S style -e SC1091 $(MODULE_SHELL)

# Loads the product as a run does and checks every catalog against every text.
test:
	cd $(RUNTIME) && cargo test --locked

# mkarchiso writes as root. Plain rm first, so a normal clean needs no password.
clean:
	cd $(RUNTIME) && cargo clean
	rm -rf $(BUILD_OUTPUT) || $(SUDO) rm -rf $(BUILD_OUTPUT)
