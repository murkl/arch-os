##############################################################################
# HOUSEKEEPING | Mirror ranking and disk health
##############################################################################

# Install packages
packages=(reflector smartmontools)
[ "$ARCH_OS_DESKTOP_ENABLED" = "true" ] && packages+=(libnotify) # Disk warning
chroot_pacman_install "${packages[@]}"

# ----------------------------------------------------------------------------

# Create reflector config (in place, reflector.service names this path)
country="$(mirror_country)"
{
    echo '# Written by Arch OS.'
    echo '--save /etc/pacman.d/mirrorlist'
    echo '--protocol https'
    echo '--age 12'
    echo '--latest 10'
    echo '--sort rate'
    if [ -n "$country" ]; then
        echo "--country \"${country}\"" # Quoted, or United States is two arguments
    fi
} >"${MNT}/etc/xdg/reflector/reflector.conf"

# Enable services
arch-chroot "$MNT" systemctl enable reflector.timer # Rank mirrors weekly
arch-chroot "$MNT" systemctl enable smartd          # SMART check, skips itself in a VM

# ----------------------------------------------------------------------------

# Check title of the disk warning (a single quote would end the string below)
if [[ "$DISK_ALERT" == *"'"* ]]; then
    log_fail "the disk warning's heading holds a single quote: ${DISK_ALERT}"
    exit 1
fi

# Create disk warning script (reaches every terminal and session)
notify_file="${MNT}/usr/local/lib/arch-os/smartd-notify"
install -D -m 755 "$(installer_data)/system/smartd-notify" "$notify_file"
notify="$(<"$notify_file")"
printf '%s\n' "${notify/'{{TITLE}}'/"$DISK_ALERT"}" >"$notify_file"

# Create smartd config
{
    echo '# Written by Arch OS. Every disk, without waking one in standby. A finding runs'
    echo '# the notifier instead of sending mail. https://wiki.archlinux.org/title/S.M.A.R.T.'
    printf '%s ' 'DEVICESCAN -a -n standby,q -m <nomailer>'
    echo '-M exec /usr/local/lib/arch-os/smartd-notify'
} >"${MNT}/etc/smartd.conf"

# Allow smartd to end without a disk that reports SMART
mkdir -p "${MNT}/etc/systemd/system/smartd.service.d"
{
    echo '# Written by Arch OS. Ends instead of failing without a disk that reports SMART,'
    echo '# as on eMMC or a USB drive.'
    echo '[Service]'
    echo 'SuccessExitStatus=17'
} >"${MNT}/etc/systemd/system/smartd.service.d/no-disk.conf"

# ----------------------------------------------------------------------------

# Skip the mirror ranking offline instead of failing it
skip_offline reflector.service
