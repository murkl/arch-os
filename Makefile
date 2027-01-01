SHELL       := bash
.SHELLFLAGS := -eu -o pipefail -c

# Set by a release. Without it, build.rs names a pre-release of the next patch.
VERSION ?=

# Module and arguments for `make run`.
MODULE ?= installer
ARGS   ?=

# The builder's cargo folder, named by the crates' panic locations. The program
# names it cargo/, since a published image carries no path of its builder.
CARGO_HOME ?= $(HOME)/.cargo

# Bash: image build and the images' own scripts.
IMAGE_SCRIPTS := images/build.sh $(wildcard images/*/airootfs/usr/local/bin/*)

# The modules, the lib.sh they share and the scripts they install.
PRODUCT_SCRIPTS := lib.sh $(shell find installer recovery -name '*.sh')

# Shell files the Installer ships into a home.
PRODUCT_SHELL := $(addprefix installer/data/,bashrc aliases)

# Listed by name, since it has no extension.
PRODUCT_PROGRAMS := installer/data/smartd-notify

# The images' initramfs hook, without extension: mkinitcpio sources its build
# part in bash, the initramfs runs its runtime part in busybox.
IMAGE_HOOK_BUILD   := images/iso/airootfs/etc/initcpio/install/arch-os-message
IMAGE_HOOK_RUNTIME := images/iso/airootfs/etc/initcpio/hooks/arch-os-message

# Empty as root, as in the workflows.
SUDO := $(shell [ "$$(id -u)" -eq 0 ] || echo sudo)

.PHONY: all deps build run lint pot test package clean

all: build

# What the targets call, beyond git and make.
deps:
	$(SUDO) pacman -S --needed --noconfirm rust archiso systemd-ukify diffutils gettext shellcheck shfmt

build:
	cd runtime && $(if $(VERSION),ARCH_OS_VERSION=$(VERSION)) \
		RUSTFLAGS="$${RUSTFLAGS:-} --remap-path-prefix=$(CARGO_HOME)=cargo" cargo build --release --locked

# Runs from source in runtime/target/run, which holds answers and log:
# `make run MODULE=recovery ARGS=--dry-run`
run:
	mkdir -p runtime/target/run
	cd runtime/target/run && cargo run --manifest-path ../../Cargo.toml -- $(MODULE) $(ARGS)

# Product scripts as the runtime runs them: bash, with lib.sh in scope.
lint:
	cd runtime && cargo fmt --check
	shfmt -d $(IMAGE_SCRIPTS) $(PRODUCT_PROGRAMS) $(PRODUCT_SCRIPTS) $(PRODUCT_SHELL) $(IMAGE_HOOK_BUILD) $(IMAGE_HOOK_RUNTIME)
	cd runtime && cargo clippy --all-targets --locked -- -D warnings
	shellcheck -x -P SCRIPTDIR -S style $(IMAGE_SCRIPTS) $(PRODUCT_PROGRAMS)
	shellcheck -x -S style $(PRODUCT_SCRIPTS)
	shellcheck -s bash -S style -e SC1091 $(PRODUCT_SHELL)
	shellcheck -s bash -S style $(IMAGE_HOOK_BUILD)
	shellcheck -s busybox -S style $(IMAGE_HOOK_RUNTIME)
	for po in po/*.po; do msgfmt -o /dev/null "$$po" || exit 1; done

# Collects every text for the translators. Run after changing one.
pot:
	cd runtime && UPDATE_POT=1 cargo test --locked the_template_holds_every_text

# Loads the product as a run does and checks the catalogs and their template.
test:
	cd runtime && cargo test --locked

# Works without VERSION, since a pre-release is installed in a virtual machine
# before every merge.
package: build
	images/build.sh runtime/target/release/arch-os dist

# mkarchiso writes as root. Plain rm first, so a normal clean needs no password.
clean:
	cd runtime && cargo clean
	rm -rf dist || $(SUDO) rm -rf dist
