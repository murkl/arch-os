# Limits and no timeline: docs/REFERENCE.md#snapshots
# https://wiki.archlinux.org/title/Snapper

# snapper creates /.snapshots itself, so the subvolume is unmounted around
# create-config and mounted again.
arch-chroot "$MNT" umount /.snapshots
arch-chroot "$MNT" rm -r /.snapshots
arch-chroot "$MNT" snapper --no-dbus -c root create-config /
arch-chroot "$MNT" btrfs subvolume delete /.snapshots
arch-chroot "$MNT" mkdir /.snapshots
arch-chroot "$MNT" mount -a

# Root only, as snapper creates it. snapper runs through sudo: an allowed group
# could delete every snapshot through snapperd without a password.
arch-chroot "$MNT" chmod 750 /.snapshots

# One argument per setting: given one string, set-config silently writes it all
# into the first key.
arch-chroot "$MNT" snapper --no-dbus -c root set-config NUMBER_LIMIT=10 TIMELINE_CREATE=no

# create-config enables the timeline timer, and set-config leaves it enabled.
arch-chroot "$MNT" systemctl disable snapper-timeline.timer

arch-chroot "$MNT" systemctl enable snapper-cleanup.timer

# One more snapshot per good start, which also holds changes made by hand.
install -D -m 755 "$(installer_data)/system/boot-snapshot.sh" "${MNT}/usr/local/lib/arch-os/boot-snapshot.sh"
cat >"${MNT}/etc/systemd/system/arch-os-boot-snapshot.service" <<'EOF'
# Written by Arch OS.
[Unit]
Description=Arch OS snapshot of the last good boot
Documentation=https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/
# No default dependencies: multi-user.target would wait for the session
# boot-complete.target waits for.
DefaultDependencies=no
Requires=boot-complete.target dbus.service
After=local-fs.target boot-complete.target dbus.service
Conflicts=shutdown.target
Before=shutdown.target

[Service]
Type=oneshot
ExecStart=/usr/local/lib/arch-os/boot-snapshot.sh

[Install]
WantedBy=multi-user.target
EOF
arch-chroot "$MNT" systemctl enable arch-os-boot-snapshot.service

chroot_pacman_install snap-pac
