# Hooks and kernel arguments: docs/REFERENCE.md#boot-chain
# https://wiki.archlinux.org/title/Mkinitcpio#Common_hooks
# https://wiki.archlinux.org/title/Systemd-boot

# One command line for the UKI and the initramfs entries:
# docs/REFERENCE.md#boot-chain
kernel_args() {
    local args=(rw) system_part id
    system_part="$(system_partition "$ARCH_OS_DISK")"

    # Read from the disk, not blkid's cache. Without it no system starts.
    if [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ]; then
        id="$(blkid -p -s UUID -o value "$system_part")"
        args+=(root=/dev/mapper/cryptroot "rd.luks.name=${id}=cryptroot")
    else
        id="$(blkid -p -s PART_ENTRY_UUID -o value "$system_part")"
        args+=("root=PARTUUID=${id}")
    fi
    if [ -z "$id" ]; then
        echo "${system_part} names no UUID" >&2
        return 1
    fi

    args+=(rootflags=subvol=@ rootfstype=btrfs)
    args+=(zswap.enabled=0) # interferes with zram
    args+=(panic=10)        # reboots, so the loader counts a failed try

    # https://wiki.archlinux.org/title/Silent_boot
    args+=(quiet vt.global_cursor_default=0 loglevel=3 rd.udev.log_level=3 systemd.show_status=auto)

    if [ "$ARCH_OS_BOOTSPLASH_ENABLED" = "true" ]; then
        args+=(splash plymouth.ignore-serial-consoles)
    fi

    [ -n "$ARCH_OS_KERNEL_ARGS" ] && args+=("$ARCH_OS_KERNEL_ARGS")
    printf '%s' "${args[*]}"
}

encrypt_hook=""
[ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ] && encrypt_hook=" sd-encrypt"
hooks="base systemd keyboard autodetect microcode modconf kms sd-vconsole block${encrypt_hook} filesystems"

# With root locked, the emergency shell waits forever, so it restarts and uses
# up the boot tries. Written before mkinitcpio, whose systemd hook copies it.
mkdir -p "${MNT}/etc/systemd/system/emergency.service.d"
cat >"${MNT}/etc/systemd/system/emergency.service.d/10-arch-os.conf" <<'EOF'
# Written by Arch OS. Root is locked, so the emergency shell would wait forever.
# 10 s to read the error, then a reboot, which counts as a failed try.
[Service]
ExecStartPre=-/usr/bin/sleep 10
ExecStart=
ExecStart=/usr/bin/systemctl --no-block reboot
EOF

# 10-, so the bootsplash (20-) and graphics (30-) drop-ins build on it.
mkdir -p "${MNT}/etc/mkinitcpio.conf.d"
cat >"${MNT}/etc/mkinitcpio.conf.d/10-arch-os.conf" <<EOF
# Written by Arch OS.
HOOKS=(${hooks})
EOF

# A UKI embeds it, otherwise mkinitcpio embeds /proc/cmdline of the live system.
# Beside initramfs entries it is what the Recovery rebuilds them from once they
# are lost.
mkdir -p "${MNT}/etc/kernel"
cmdline="$(kernel_args)"
printf '%s' "$cmdline" >"${MNT}/etc/kernel/cmdline"

# Secure Boot always means a UKI: https://wiki.archlinux.org/title/Unified_kernel_image
kind=image
secure_boot_wanted && kind=uki
if [ "$kind" = uki ]; then
    mkdir -p "${MNT}${UKI_DIR}"

    # Before the first snapshot: one without the keys cannot sign what it
    # rebuilds. From here on sbctl's hook signs every image.
    arch-chroot "$MNT" sbctl create-keys || echo "Secure Boot: creating the keys failed, nothing will be signed" >&2

    # Signed at the source bootctl and systemd-boot-update copy from. -s makes
    # sbctl's hook sign every update again.
    stub=/usr/lib/systemd/boot/efi/systemd-bootx64.efi
    arch-chroot "$MNT" sbctl sign -s -o "${stub}.signed" "$stub" || echo "signing systemd-boot failed" >&2
fi

# Written in full: mkinitcpio's own preset has no fallback image, which a boot
# entry points at.
boot_preset "$MNT" "$kind"

# The kernel where the preset builds from. pacstrap left it in /boot.
image="$(kernel_image "$MNT" "$KERNEL")"
if [ "$image" != "/boot/vmlinuz-${KERNEL}" ]; then
    mkdir -p "${MNT}$(dirname "$image")"
    mv "${MNT}/boot/vmlinuz-${KERNEL}" "${MNT}${image}"
fi
arch-chroot "$MNT" mkinitcpio -P

# The kernel package's plain initramfs images, which nothing updates with UKIs.
if [ "$kind" = uki ]; then
    rm -f "${MNT}/boot/initramfs-${KERNEL}.img" "${MNT}/boot/initramfs-${KERNEL}-fallback.img"
fi

# Outside the chroot: inside it bootctl cannot tell the EFI partition and
# writes a firmware entry that points nowhere.
bootctl --root="$MNT" --esp-path=/boot --variables=yes install

# A UKI embeds the command line, an initramfs entry carries it.
cmdline=""
[ "$kind" = uki ] || cmdline="$(<"${MNT}/etc/kernel/cmdline")"
boot_entries "$MNT" "$kind" "$cmdline"

clear_loader_default

arch-chroot "$MNT" systemctl enable systemd-boot-update.service

# The quiet boot hides the cursor on every console. agetty expands \e, so the
# issue file shows it again before each login.
mkdir -p "${MNT}/etc/issue.d"
cat >"${MNT}/etc/issue.d/cursor.issue" <<'EOF'
\e[?25h
EOF
install -D -m 644 "$(installer_data)/system/watchdog.conf" "${MNT}/etc/systemd/system.conf.d/10-arch-os.conf"
