##############################################################################
# PACSTRAP | Base system
##############################################################################

# Package choice: docs/REFERENCE.md
# https://wiki.archlinux.org/title/Installation_guide#Install_essential_packages

# Core packages
packages=("$KERNEL" base sudo)
packages+=(mkinitcpio) # Named, pacman would pick any initramfs provider
packages+=(zram-generator networkmanager)
packages+=(btrfs-progs snapper)
packages+=(dosfstools)     # Check of the EFI partition at boot
packages+=(pacman-contrib) # paccache, pacman keeps every version

# Firmware (a VM needs it only for a passed through GPU)
if ! on_virtual_machine || [ -n "$(graphics_cards)" ]; then
    packages+=(linux-firmware sof-firmware wireless-regdb)
else
    log_info "virtual machine without a GPU of its own, skipping linux-firmware"
fi

# Editor, manuals & ssh client
packages+=("$ARCH_OS_EDITOR" man-db man-pages openssh)

# Microcode (a VM has the one of its host)
# https://wiki.archlinux.org/title/Microcode
microcode="$(microcode)"
[ -n "$microcode" ] && ! on_virtual_machine && packages+=("$microcode")

# Secure Boot
secure_boot_wanted && packages+=(sbctl)

# ----------------------------------------------------------------------------

# Set console keymap & font (before pacstrap, the kernel install builds an
# initramfs that reads it)
font="$(console_font)"
mkdir -p "${MNT}/etc"
{
    echo "KEYMAP=${ARCH_OS_VCONSOLE_KEYMAP}"
    if [ -n "$font" ]; then echo "FONT=${font}"; fi
} >"${MNT}/etc/vconsole.conf"

# Install core packages (the longest download, a mirror may stall)
if ! process_retry "$RETRIES" pacstrap pacstrap -K "$MNT" "${packages[@]}"; then
    log_fail "installing the base system failed after ${RETRIES} attempts"
    check_online || exit "$EXIT_OFFLINE"
    exit 1
fi

# Generate /etc/fstab
genfstab -U "$MNT" >>"${MNT}/etc/fstab"
