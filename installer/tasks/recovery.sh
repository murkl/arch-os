##############################################################################
# RECOVERY | Recovery partition and its boot entry
##############################################################################

# Boot flow: docs/REFERENCE.md#recovery-partition

recovery_part="$(recovery_partition "$ARCH_OS_DISK")"

# Copy image
dd if="${RECOVERY_IMAGE}/recovery.img" of="$recovery_part" bs=4M conv=fsync status=none

# Copy boot image (systemd-boot lists EFI/Linux by itself)
mkdir -p "${MNT}/boot/EFI/Linux"
cp "${RECOVERY_IMAGE}/recovery.efi" "${MNT}${RECOVERY_EFI}"

# Create firmware entry, for a keyboard that cannot open the loader menu. Not in
# the boot order, an Insyde firmware (Dell XPS L421X) moves it to the front.
# https://wiki.archlinux.org/title/Unified_kernel_image#Directly_from_UEFI
loader="${RECOVERY_EFI#/boot}"
efibootmgr --create-only --disk "$ARCH_OS_DISK" --part 1 \
    --label "Arch OS Recovery" --loader "${loader//\//\\}"

# ----------------------------------------------------------------------------

# Create answers of the Recovery, on the only partition readable before the
# passphrase (no disk, /dev/sda is only the name of this boot)
seed_dir="${MNT}/boot/EFI/arch-os-recovery"
mkdir -p "$seed_dir"
{
    echo "# Written by Arch OS. Read by the Recovery."
    echo "MODULE_LANGUAGE='${MODULE_LANGUAGE}'"
    echo "ARCH_OS_RECOVERY_KEYMAP='${ARCH_OS_VCONSOLE_KEYMAP}'"
} >"${seed_dir}/recovery.conf"

# ----------------------------------------------------------------------------

# Hide the partition from the file manager (by PARTUUID, a Recovery update keeps
# it). An empty value would match whole disks too.
mkdir -p "${MNT}/etc/udev/rules.d"
partuuid="$(blkid -p -s PART_ENTRY_UUID -o value "$recovery_part")"
if [ -z "$partuuid" ]; then
    log_fail "${recovery_part} names no PARTUUID"
    exit 1
fi
{
    echo '# Written by Arch OS. Hides the Recovery partition from the file manager.'
    echo 'ENV{ID_PART_ENTRY_UUID}=="'"${partuuid}"'", ENV{UDISKS_IGNORE}="1"'
} >"${MNT}/etc/udev/rules.d/90-arch-os-recovery.rules"
