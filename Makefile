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

# archiso profiles of the ISO and the Recovery.
IMAGES := iso recovery/image

# Their own scripts, the rest comes from archiso's releng profile.
IMAGE_SCRIPTS := $(IMAGES:%=%/profiledef.sh) $(wildcard $(IMAGES:%=%/airootfs/usr/local/bin/arch-os*))

# The modules, what both share and the scripts an installed system gets.
PRODUCT_SCRIPTS := $(wildcard runtime/*.sh installer/*.sh installer/tasks/*.sh installer/data/system/*.sh recovery/*.sh recovery/tasks/*.sh)

# Shell files the Installer ships into a home.
PRODUCT_SHELL := $(addprefix installer/data/shell/,bashrc aliases)

# Listed by name, since it has no extension.
PRODUCT_PROGRAMS := installer/data/system/smartd-notify

# The images' initramfs hook, without extension: mkinitcpio sources its build
# part in bash, the initramfs runs its runtime part in busybox.
IMAGE_HOOK_BUILD   := $(IMAGES:%=%/airootfs/etc/initcpio/install/arch-os-message)
IMAGE_HOOK_RUNTIME := $(IMAGES:%=%/airootfs/etc/initcpio/hooks/arch-os-message)

# Boot splash of both images. Pinned, so local and release builds match.
PLYMOUTH_THEME_REPO := https://github.com/murkl/plymouth-theme-arch-os
PLYMOUTH_THEME_REF  := 0a139c0e2267a92a93bec960860dce0ea6182403
PLYMOUTH_THEME_SRC  ?= dist/plymouth-theme-$(PLYMOUTH_THEME_REF)/src/theme

BIN := runtime/target/release/arch-os

# Read off the built program, so an image is named after what it ships.
IMAGE_VERSION = $(shell $(BIN) --version | cut -d' ' -f2)
RECOVERY_DIR  = dist/arch-os-$(IMAGE_VERSION)-recovery
# What arch-os-seed runs, as every installed system has it.
SEED_LIB      = dist/work/recovery/image/airootfs/usr/local/lib/arch-os
MKARCHISO     = ARCH_OS_VERSION=$(IMAGE_VERSION) mkarchiso -v

# Empty as root, as in the workflows.
SUDO := $(shell [ "$$(id -u)" -eq 0 ] || echo sudo)

.PHONY: all deps build run lint pot test package clean

all: build

# What the targets call, beyond git and make.
deps:
	$(SUDO) pacman -S --needed --noconfirm rust archiso systemd-ukify gettext shellcheck shfmt

build:
	cd runtime && $(if $(VERSION),ARCH_OS_VERSION=$(VERSION)) \
		RUSTFLAGS="$${RUSTFLAGS:-} --remap-path-prefix=$(CARGO_HOME)=cargo" cargo build --release --locked

# Runs from source in runtime/target/run, which holds answers and log:
# `make run MODULE=recovery ARGS=--dry-run`
run:
	mkdir -p runtime/target/run
	cd runtime/target/run && cargo run --manifest-path ../../Cargo.toml -- $(MODULE) $(ARGS)

# Tasks are checked as they run: bash, with their module's functions in scope.
lint:
	cd runtime && cargo fmt --check
	shfmt -d $(IMAGE_SCRIPTS) $(PRODUCT_PROGRAMS) $(PRODUCT_SCRIPTS) $(PRODUCT_SHELL) $(IMAGE_HOOK_BUILD) $(IMAGE_HOOK_RUNTIME)
	cd runtime && cargo clippy --all-targets --locked -- -D warnings
	shellcheck -x -P SCRIPTDIR -S style $(IMAGE_SCRIPTS) $(PRODUCT_PROGRAMS) $(PRODUCT_SCRIPTS)
	shellcheck -s bash -S style -e SC1091 $(PRODUCT_SHELL)
	shellcheck -s bash -S style $(IMAGE_HOOK_BUILD)
	shellcheck -s busybox -S style $(IMAGE_HOOK_RUNTIME)
	for po in po/*.po; do msgfmt -o /dev/null "$$po"; done

# Collects every text for the translators. Run after changing one.
pot:
	cd runtime && UPDATE_POT=1 cargo test --locked the_template_holds_every_text

# Loads the product as a run does, checks the catalogs and their template.
test:
	cd runtime && cargo test --locked

$(PLYMOUTH_THEME_SRC)/arch-os.plymouth:
	rm -rf dist/plymouth-theme-*
	git clone -q --no-checkout $(PLYMOUTH_THEME_REPO) dist/plymouth-theme-$(PLYMOUTH_THEME_REF)
	git -C dist/plymouth-theme-$(PLYMOUTH_THEME_REF) checkout -q $(PLYMOUTH_THEME_REF)

# Copies profile $(1) to dist/work and adds the splash and the program.
define profile
	mkdir -p dist/work/$(1)
	cp -R $(1)/. dist/work/$(1)
	mkdir -p dist/work/$(1)/airootfs/usr/share/plymouth/themes
	cp -R $(PLYMOUTH_THEME_SRC) dist/work/$(1)/airootfs/usr/share/plymouth/themes/arch-os
	install -D -t dist/work/$(1)/airootfs/opt/arch-os $(BIN)
endef

# Without root, mkarchiso's files belong to the user's subordinate IDs.
remove = rm -rf $(1) 2>/dev/null || unshare --map-auto --map-root-user rm -rf $(1)

# Works without VERSION, since a pre-release is installed in a virtual machine
# before every merge. The Recovery first, since the ISO carries it: its root file
# system signed with a key per build, on a partition image with a UUID per build.
package: build $(PLYMOUTH_THEME_SRC)/arch-os.plymouth
	$(call remove,dist/work)
	rm -rf $(RECOVERY_DIR)
	$(call profile,recovery/image)
	install -D -t $(SEED_LIB) installer/data/system/boot-tries.sh
	. recovery/recovery.sh && echo "BOOT_TRIES=$$BOOT_TRIES" >$(SEED_LIB)/boot-tries.env
	openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -subj "/CN=Arch OS Recovery" \
		-not_before 19700101000000Z -not_after 99991231235959Z -keyout dist/work/key.pem -out dist/work/cert.pem
	$(MKARCHISO) -m netboot -c "dist/work/cert.pem dist/work/key.pem" \
		-w dist/work/recovery-build -o dist/work/netboot dist/work/recovery/image
	mkdir -p $(RECOVERY_DIR) dist/work/partition/arch/x86_64
	cp dist/work/netboot/arch/x86_64/airootfs.erofs{,.cms.sig} dist/work/partition/arch/x86_64
	uuid=$$(uuidgen); \
	mkfs.erofs --quiet --all-root -U "$$uuid" $(RECOVERY_DIR)/recovery.img dist/work/partition; \
	ukify build --output=$(RECOVERY_DIR)/recovery.efi \
		--linux=dist/work/netboot/arch/boot/x86_64/vmlinuz-linux \
		--initrd=dist/work/netboot/arch/boot/x86_64/initramfs-linux.img \
		--os-release="$$(cat recovery/image/os-release; echo IMAGE_VERSION=$(IMAGE_VERSION))" \
		--cmdline="$$(cat recovery/image/cmdline) archisodevice=UUID=$$uuid"
	tar -cf $(RECOVERY_DIR)-x86_64.tar --owner=0 --group=0 --sort=name -C dist $(notdir $(RECOVERY_DIR))
	$(call profile,iso)
	install -D -m 644 -t "dist/work/iso/airootfs$$(. installer/installer.sh && echo "$$RECOVERY_IMAGE")" $(RECOVERY_DIR)/recovery.{img,efi}
	$(MKARCHISO) -w dist/work/iso-build -o dist dist/work/iso
	$(call remove,dist/work)

clean:
	cd runtime && cargo clean
	$(call remove,dist)
