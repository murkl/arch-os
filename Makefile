# The only task runner. The release runs the same targets.
#
#   runtime/target/release/arch-os             build: the runtime with product/ and po/ embedded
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
PRODUCT := product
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

# A script, not a target, taking its input as arguments.
IMAGES      := images
IMAGE_BUILD := $(IMAGES)/build.sh

# ////////////////////////////////////////////////////////////////////////////
# THE SCRIPTS | Grouped by dialect
# ////////////////////////////////////////////////////////////////////////////

# Bash: image build and the images' own scripts.
IMAGE_SCRIPTS := $(IMAGE_BUILD) $(wildcard $(IMAGES)/*/airootfs/usr/local/bin/*)

# The modules, the lib.sh they share and the scripts they install.
PRODUCT_SCRIPTS := $(shell find $(PRODUCT) -name '*.sh')

# Shell files the Installer ships into a home.
PRODUCT_SHELL := $(addprefix $(PRODUCT)/installer/data/,bashrc aliases)

# Listed by name, since it has no extension.
PRODUCT_PROGRAMS := $(PRODUCT)/installer/data/smartd-notify

# The images' initramfs hook, without extension: mkinitcpio sources its build
# part in bash, the initramfs runs its runtime part in busybox.
IMAGE_HOOK_BUILD   := $(IMAGES)/bootsplash/install/arch-os-message
IMAGE_HOOK_RUNTIME := $(IMAGES)/bootsplash/hooks/arch-os-message

# ////////////////////////////////////////////////////////////////////////////
# THE PACKAGES | What the targets call, beyond git and make
# ////////////////////////////////////////////////////////////////////////////

PACKAGES := rust archiso systemd-ukify diffutils gettext shellcheck shfmt

# ////////////////////////////////////////////////////////////////////////////
# HOUSEKEEPING
# ////////////////////////////////////////////////////////////////////////////

# Empty as root, as in the release.
SUDO := $(shell [ "$$(id -u)" -eq 0 ] || echo sudo)

.PHONY: all deps build run image iso pot fmt lint test clean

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
	$(IMAGE_BUILD) $(BIN) $(DIST_DIR)

# .WAIT, since the images embed the program.
iso: build .WAIT image

# ////////////////////////////////////////////////////////////////////////////
# CHECKS
# ////////////////////////////////////////////////////////////////////////////

fmt:
	cd $(RUNTIME) && cargo fmt
	shfmt -w $(IMAGE_SCRIPTS) $(PRODUCT_PROGRAMS) $(PRODUCT_SCRIPTS) $(PRODUCT_SHELL) $(IMAGE_HOOK_BUILD) $(IMAGE_HOOK_RUNTIME)

# Product scripts as the runtime runs them: bash, with lib.sh in scope.
lint:
	cd $(RUNTIME) && cargo clippy --all-targets --locked -- -D warnings
	shellcheck -x -P SCRIPTDIR -S style $(IMAGE_SCRIPTS) $(PRODUCT_PROGRAMS)
	shellcheck -x -S style $(PRODUCT_SCRIPTS)
	shellcheck -s bash -S style -e SC1091 $(PRODUCT_SHELL)
	shellcheck -s bash -S style $(IMAGE_HOOK_BUILD)
	shellcheck -s busybox -S style $(IMAGE_HOOK_RUNTIME)
	for po in po/*.po; do msgfmt -o /dev/null "$$po" || exit 1; done

# Collects every text for the translators. Run after changing one.
pot:
	cd $(RUNTIME) && UPDATE_POT=1 cargo test --locked the_template_holds_every_text

# Loads the product as a run does and checks the catalogs and their template.
test:
	cd $(RUNTIME) && cargo test --locked

# mkarchiso writes as root. Plain rm first, so a normal clean needs no password.
clean:
	cd $(RUNTIME) && cargo clean
	rm -rf $(DIST_DIR) || $(SUDO) rm -rf $(DIST_DIR)
