##############################################################################
# ARCH OS | Build, check and package
##############################################################################

SHELL       := bash
.SHELLFLAGS := -eu -o pipefail -c

# ARGUMENTS (make run MODULE=recovery ARGS=--dry-run). Without VERSION, build.rs
# names a pre-release of the next patch.
VERSION ?=
MODULE  ?= installer
ARGS    ?=

# BOOT SPLASH (of both images, pinned, so local and release builds match)
PLYMOUTH_THEME_REPO := https://github.com/murkl/plymouth-theme-arch-os
PLYMOUTH_THEME_REF  := 0a139c0e2267a92a93bec960860dce0ea6182403
PLYMOUTH_THEME_SRC  ?= dist/plymouth-theme-$(PLYMOUTH_THEME_REF)/src/theme

# FILES (the two archiso profiles and every shell script except those of archiso)
IMAGES      := iso recovery/image
SHELL_FILES := $(wildcard \
	runtime/*.sh \
	installer/*.sh \
	installer/tasks/*.sh \
	installer/data/shell/aliases \
	installer/data/shell/bashrc \
	installer/data/system/*.sh \
	installer/data/system/smartd-notify \
	recovery/*.sh \
	recovery/tasks/*.sh \
	$(IMAGES:%=%/profiledef.sh) \
	$(IMAGES:%=%/airootfs/usr/local/bin/arch-os*) \
	$(IMAGES:%=%/airootfs/etc/initcpio/*/arch-os-message))

# SUDO (empty as root, as in the workflows)
SUDO := $(shell [ "$$(id -u)" -eq 0 ] || echo sudo)

.PHONY: all deps build run lint pot test package recovery-image iso-image clean

all: build

# ////////////////////////////////////////////////////////////////////////////
# PROGRAM
# ////////////////////////////////////////////////////////////////////////////

# Install what the targets call, beyond git and make
deps:
	$(SUDO) pacman -S --needed --noconfirm rust archiso systemd-ukify gettext shellcheck shfmt

# Build program
build:
	cd runtime && $(if $(VERSION),ARCH_OS_VERSION=$(VERSION)) cargo build --release --locked

# Start program (the folder it starts in holds its answers and log)
run:
	mkdir -p runtime/target/run
	cd runtime/target/run && cargo run --manifest-path ../../Cargo.toml -- $(MODULE) $(ARGS)

# Check format & code
lint:
	cd runtime && cargo fmt --check
	cd runtime && cargo clippy --all-targets --locked -- -D warnings
	shfmt -d $(SHELL_FILES)
	shellcheck -x -P SCRIPTDIR $(SHELL_FILES)
	for po in po/*.po; do msgfmt -o /dev/null "$$po"; done

# Run tests
test:
	cd runtime && cargo test --locked

# Collect every text for the translators (after changing one)
pot:
	cd runtime && UPDATE_POT=1 cargo test --locked the_template_holds_every_text

# Remove builds
clean:
	cd runtime && cargo clean
	$(call remove,dist)

# ////////////////////////////////////////////////////////////////////////////
# IMAGES
# ////////////////////////////////////////////////////////////////////////////

# BUILD
BIN  := runtime/target/release/arch-os
WORK := dist/work

# RELEASE (read off the built program, an image is named after what it ships)
IMAGE_VERSION = $(shell $(BIN) --version | cut -d' ' -f2)
RECOVERY      = dist/arch-os-$(IMAGE_VERSION)-recovery
MKARCHISO     = ARCH_OS_VERSION=$(IMAGE_VERSION) mkarchiso -v

# ----------------------------------------------------------------------------

# Remove files (without root, those of mkarchiso belong to the user's
# subordinate IDs)
remove = rm -rf $(1) 2>/dev/null || unshare --map-auto --map-root-user rm -rf $(1)

# Copy profile $(1) to the work folder and add the splash and the program
define profile
	mkdir -p $(WORK)/$(1)
	cp -R $(1)/. $(WORK)/$(1)
	mkdir -p $(WORK)/$(1)/airootfs/usr/share/plymouth/themes
	cp -R $(PLYMOUTH_THEME_SRC) $(WORK)/$(1)/airootfs/usr/share/plymouth/themes/arch-os
	install -D -t $(WORK)/$(1)/airootfs/opt/arch-os $(BIN)
endef

# ----------------------------------------------------------------------------

# Build images (also without VERSION, a pre-release is installed in a virtual
# machine before every merge)
package: iso-image
	$(call remove,$(WORK))

# Download boot splash
$(PLYMOUTH_THEME_SRC)/arch-os.plymouth:
	rm -rf dist/plymouth-theme-*
	git clone -q -c advice.detachedHead=false --depth 1 --revision=$(PLYMOUTH_THEME_REF) \
		$(PLYMOUTH_THEME_REPO) dist/plymouth-theme-$(PLYMOUTH_THEME_REF)

# Build Recovery (a root file system signed with a key per build, on a partition
# with a UUID per build, and the kernel that starts it)
recovery-image: UUID := $(shell uuidgen)
recovery-image: build $(PLYMOUTH_THEME_SRC)/arch-os.plymouth
	$(call remove,$(WORK))
	rm -rf $(RECOVERY)
	mkdir -p $(RECOVERY) $(WORK)/partition/arch/x86_64
	$(call profile,recovery/image)

# Add what arch-os-seed runs, as every installed system has it
	install -D -t $(WORK)/recovery/image/airootfs/usr/local/lib/arch-os installer/data/system/boot-tries.sh
	. recovery/recovery.sh && echo "BOOT_TRIES=$$BOOT_TRIES" \
		>$(WORK)/recovery/image/airootfs/usr/local/lib/arch-os/boot-tries.env

# Create key
	openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -subj "/CN=Arch OS Recovery" \
		-not_before 19700101000000Z -not_after 99991231235959Z -keyout $(WORK)/key.pem -out $(WORK)/cert.pem

# Create root file system & partition
	$(MKARCHISO) -m netboot -c "$(WORK)/cert.pem $(WORK)/key.pem" \
		-w $(WORK)/recovery-build -o $(WORK)/netboot $(WORK)/recovery/image
	cp $(WORK)/netboot/arch/x86_64/airootfs.erofs{,.cms.sig} $(WORK)/partition/arch/x86_64
	mkfs.erofs --quiet --all-root -U $(UUID) $(RECOVERY)/recovery.img $(WORK)/partition

# Create boot image
	ukify build --output=$(RECOVERY)/recovery.efi \
		--linux=$(WORK)/netboot/arch/boot/x86_64/vmlinuz-linux \
		--initrd=$(WORK)/netboot/arch/boot/x86_64/initramfs-linux.img \
		--os-release="$$(cat recovery/image/os-release; echo IMAGE_VERSION=$(IMAGE_VERSION))" \
		--cmdline="$$(cat recovery/image/cmdline) archisodevice=UUID=$(UUID)"

# Pack both
	tar -cf $(RECOVERY)-x86_64.tar --owner=0 --group=0 --sort=name -C dist $(notdir $(RECOVERY))

# Build ISO (carries the Recovery where the Installer looks for it)
iso-image: recovery-image
	$(call profile,iso)
	install -D -m 644 -t "$(WORK)/iso/airootfs$$(. installer/installer.sh && echo "$$RECOVERY_IMAGE")" \
		$(RECOVERY)/recovery.{img,efi}
	$(MKARCHISO) -w $(WORK)/iso-build -o dist $(WORK)/iso
