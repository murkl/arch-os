##############################################################################
# BOOTLOADER | systemd-boot, mkinitcpio and kernel command line
##############################################################################

# docs/REFERENCE.md#boot-chain
# https://wiki.archlinux.org/title/Mkinitcpio#Common_hooks
# https://wiki.archlinux.org/title/Systemd-boot

# Kernel args of the UKI and the initramfs entries
kernel_args() {
    local args=(rw)
    local system_part uuid
    system_part="$(system_partition "$ARCH_OS_DISK")"

    # Root (read from the disk, not from the cache of blkid)
    if [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ]; then
        uuid="$(blkid -p -s UUID -o value "$system_part")"
        args+=("root=/dev/mapper/cryptroot" "rd.luks.name=${uuid}=cryptroot")
    else
        uuid="$(blkid -p -s PART_ENTRY_UUID -o value "$system_part")"
        args+=("root=PARTUUID=${uuid}")
    fi
    args+=("rootflags=subvol=@" "rootfstype=btrfs")

    # No system starts without it
    if [ -z "$uuid" ]; then
        log_fail "${system_part} names no UUID"
        return 1
    fi

    args+=("zswap.enabled=0") # Interferes with zram
    args+=("panic=10")        # Reboots, the loader counts a failed try

    # Silent boot (https://wiki.archlinux.org/title/Silent_boot)
    args+=("quiet" "vt.global_cursor_default=0" "loglevel=3")
    args+=("rd.udev.log_level=3" "systemd.show_status=auto")

    # Bootsplash
    if [ "$ARCH_OS_BOOTSPLASH_ENABLED" = "true" ]; then
        args+=("splash" "plymouth.ignore-serial-consoles")
    fi

    # Additional kernel parameters
    [ -n "$ARCH_OS_KERNEL_ARGS" ] && args+=("$ARCH_OS_KERNEL_ARGS")

    printf '%s' "${args[*]}"
}

# ----------------------------------------------------------------------------

# Restart from the emergency shell, it would wait forever with root locked.
# Created before mkinitcpio, whose systemd hook copies it.
mkdir -p "${MNT}/etc/systemd/system/emergency.service.d"
{
    echo '# Written by Arch OS. Root is locked, so the emergency shell would wait forever.'
    echo '# 10 s to read the error, then a reboot, which counts as a failed try.'
    echo '[Service]'
    echo 'ExecStartPre=-/usr/bin/sleep 10'
    echo 'ExecStart='
    echo 'ExecStart=/usr/bin/systemctl --no-block reboot'
} >"${MNT}/etc/systemd/system/emergency.service.d/10-arch-os.conf"

# ----------------------------------------------------------------------------

# Create mkinitcpio config (bootsplash adds 20-, graphics adds 30-)
hooks="base systemd keyboard autodetect microcode modconf kms sd-vconsole block"
[ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ] && hooks+=" sd-encrypt"
hooks+=" filesystems"
mkdir -p "${MNT}/etc/mkinitcpio.conf.d"
{
    echo "# Written by Arch OS."
    echo "HOOKS=(${hooks})"
} >"${MNT}/etc/mkinitcpio.conf.d/10-arch-os.conf"

# Create kernel command line (a UKI embeds it, the Recovery rebuilds lost
# initramfs entries from it)
mkdir -p "${MNT}/etc/kernel"
cmdline="$(kernel_args)"
printf '%s' "$cmdline" >"${MNT}/etc/kernel/cmdline"

# ----------------------------------------------------------------------------

# Secure Boot always means a UKI
# https://wiki.archlinux.org/title/Unified_kernel_image
kind="image"
secure_boot_wanted && kind="uki"

if [ "$kind" = "uki" ]; then
    mkdir -p "${MNT}${UKI_DIR}"

    # Create keys (before the first snapshot, one without them signs nothing).
    # From here on sbctl's hook signs every image.
    arch-chroot "$MNT" sbctl create-keys ||
        log_warn "Secure Boot: creating the keys failed, nothing will be signed"

    # Sign systemd-boot at the source of its updates (-s repeats it on updates)
    stub="/usr/lib/systemd/boot/efi/systemd-bootx64.efi"
    arch-chroot "$MNT" sbctl sign -s -o "${stub}.signed" "$stub" ||
        log_warn "signing systemd-boot failed"
fi

# ----------------------------------------------------------------------------

# Create mkinitcpio preset (the default one has no fallback image)
boot_preset "$MNT" "$kind"

# Move the kernel where the preset builds from (pacstrap left it in /boot)
image="$(kernel_image "$MNT" "$KERNEL")"
if [ "$image" != "/boot/vmlinuz-${KERNEL}" ]; then
    mkdir -p "${MNT}$(dirname "$image")"
    mv "${MNT}/boot/vmlinuz-${KERNEL}" "${MNT}${image}"
fi

# Rebuild initial ram disk
arch-chroot "$MNT" mkinitcpio -P

# Remove the initramfs images of the kernel package, nothing updates them
if [ "$kind" = "uki" ]; then
    rm -f "${MNT}/boot/initramfs-${KERNEL}.img" "${MNT}/boot/initramfs-${KERNEL}-fallback.img"
fi

# ----------------------------------------------------------------------------

# Install systemd-boot (inside the chroot bootctl cannot tell the EFI partition
# and writes a firmware entry that points nowhere)
bootctl --root="$MNT" --esp-path=/boot --variables=yes install

# Create boot entries (only an initramfs entry carries the command line)
cmdline=""
[ "$kind" = "uki" ] || cmdline="$(<"${MNT}/etc/kernel/cmdline")"
boot_entries "$MNT" "$kind" "$cmdline"
clear_loader_default

# Enable systemd-boot updates
arch-chroot "$MNT" systemctl enable systemd-boot-update.service

# ----------------------------------------------------------------------------

# Show the cursor before each login, the quiet boot hides it (agetty expands \e)
mkdir -p "${MNT}/etc/issue.d"
printf '%s\n' '\e[?25h' >"${MNT}/etc/issue.d/cursor.issue"

# Create watchdog config
install -D -m 644 "$(installer_data)/system/watchdog.conf" \
    "${MNT}/etc/systemd/system.conf.d/10-arch-os.conf"
