packages=(reflector smartmontools)
# notify-send, for a disk warning on the desktop.
[ "$ARCH_OS_DESKTOP_ENABLED" = "true" ] && packages+=(libnotify)
chroot_pacman_install "${packages[@]}"

# Overwritten in place, since reflector.service names this path in its command
# line and its sandbox. Quoted, or United States is two arguments.
cat >"${MNT}/etc/xdg/reflector/reflector.conf" <<'EOF'
# Written by Arch OS.
--save /etc/pacman.d/mirrorlist
--protocol https
--age 12
--latest 10
--sort rate
EOF
country="$(mirror_country)"
if [ -n "$country" ]; then
    printf -- '--country "%s"\n' "$country" >>"${MNT}/etc/xdg/reflector/reflector.conf"
fi

arch-chroot "$MNT" systemctl enable reflector.timer
arch-chroot "$MNT" systemctl enable smartd # skips itself in a guest

# A failing disk reaches every terminal and session, not just the journal. A
# single quote in the heading's translation would end the script's string.
if [[ "$DISK_ALERT" == *"'"* ]]; then
    echo "the disk warning's heading holds a single quote: ${DISK_ALERT}" >&2
    exit 1
fi
install -D -m 755 "$(installer_data)/system/smartd-notify" "${MNT}/usr/local/lib/arch-os/smartd-notify"
notify="$(<"${MNT}/usr/local/lib/arch-os/smartd-notify")"
printf '%s\n' "${notify/'{{TITLE}}'/"$DISK_ALERT"}" >"${MNT}/usr/local/lib/arch-os/smartd-notify"
cat >"${MNT}/etc/smartd.conf" <<'EOF'
# Written by Arch OS. Every disk, without waking one in standby. A finding runs
# the notifier instead of sending mail. https://wiki.archlinux.org/title/S.M.A.R.T.
DEVICESCAN -a -n standby,q -m <nomailer> -M exec /usr/local/lib/arch-os/smartd-notify
EOF
mkdir -p "${MNT}/etc/systemd/system/smartd.service.d"
cat >"${MNT}/etc/systemd/system/smartd.service.d/no-disk.conf" <<'EOF'
# Written by Arch OS. Ends instead of failing without a disk that reports SMART,
# as on eMMC or a USB drive.
[Service]
SuccessExitStatus=17
EOF

# Skipped offline instead of failed.
skip_offline reflector.service
