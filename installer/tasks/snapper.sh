##############################################################################
# SNAPPER | Snapshots around package changes and good boots
##############################################################################

# Limits and no timeline: docs/REFERENCE.md#snapshots
# https://wiki.archlinux.org/title/Snapper

# Create snapper config (creates /.snapshots itself, so the subvolume is
# unmounted around it)
arch-chroot "$MNT" umount /.snapshots
arch-chroot "$MNT" rm -r /.snapshots
arch-chroot "$MNT" snapper --no-dbus -c root create-config /
arch-chroot "$MNT" btrfs subvolume delete /.snapshots
arch-chroot "$MNT" mkdir /.snapshots
arch-chroot "$MNT" mount -a

# Allow root only (an allowed group could delete every snapshot)
arch-chroot "$MNT" chmod 750 /.snapshots

# Modify snapper config (one argument per setting, a single string would be
# written into the first key)
arch-chroot "$MNT" snapper --no-dbus -c root set-config NUMBER_LIMIT=10 TIMELINE_CREATE=no

# Enable snapper services (create-config enables the timeline)
arch-chroot "$MNT" systemctl disable snapper-timeline.timer
arch-chroot "$MNT" systemctl enable snapper-cleanup.timer

# ----------------------------------------------------------------------------

# Create boot snapshot service, one snapshot per good start
install -D -m 755 "$(installer_data)/system/boot-snapshot.sh" \
    "${MNT}/usr/local/lib/arch-os/boot-snapshot.sh"
{
    echo '# Written by Arch OS.'
    echo '[Unit]'
    echo 'Description=Arch OS snapshot of the last good boot'
    echo 'Documentation=https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/'
    echo '# No default dependencies: multi-user.target would wait for the session'
    echo '# boot-complete.target waits for.'
    echo 'DefaultDependencies=no'
    echo 'Requires=boot-complete.target dbus.service'
    echo 'After=local-fs.target boot-complete.target dbus.service'
    echo 'Conflicts=shutdown.target'
    echo 'Before=shutdown.target'
    echo
    echo '[Service]'
    echo 'Type=oneshot'
    echo 'ExecStart=/usr/local/lib/arch-os/boot-snapshot.sh'
    echo
    echo '[Install]'
    echo 'WantedBy=multi-user.target'
} >"${MNT}/etc/systemd/system/arch-os-boot-snapshot.service"
arch-chroot "$MNT" systemctl enable arch-os-boot-snapshot.service

# ----------------------------------------------------------------------------

# Install snapper pacman hook
chroot_pacman_install snap-pac
