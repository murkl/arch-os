# sysctl ignores unknown keys silently, so each is checked under /proc/sys.
sysctl_keys_exist() {
    local keys key
    keys="$(sed -n 's/^[[:space:]]*\([a-z][a-z0-9._-]*\)[[:space:]]*=.*/\1/p' "$1")"

    # An empty key list would pass unchecked.
    [ -n "$keys" ] || {
        echo "${1}: no keys" >&2
        return 1
    }

    while read -r key; do
        [ -e "/proc/sys/${key//.//}" ] || {
            echo "${1}: ${key} unknown to this kernel" >&2
            return 1
        }
    done <<<"$keys"
}

grep -qx "LANG=${ARCH_OS_LOCALE_LANG}.UTF-8" "${MNT}/etc/locale.conf"
# Inside the new system: from outside, the absolute link resolves into the live
# system.
arch-chroot "$MNT" test -f /etc/localtime
# Read the way set-wireless-regdom reads it: a listed country or none.
if [ -f "${MNT}/etc/conf.d/wireless-regdom" ]; then
    regdom="$(bash -c '. "$1" && echo "${WIRELESS_REGDOM:-}"' _ "${MNT}/etc/conf.d/wireless-regdom")"
    [ -z "$regdom" ] || grep -qxF "#WIRELESS_REGDOM=\"${regdom}\"" "${MNT}/etc/conf.d/wireless-regdom"
fi
sysctl_keys_exist "${MNT}/etc/sysctl.d/99-vm-zram-parameters.conf"
arch-chroot "$MNT" systemctl is-enabled btrfs-scrub@-.timer >/dev/null
arch-chroot "$MNT" systemctl is-enabled paccache.timer >/dev/null
arch-chroot "$MNT" systemctl is-enabled systemd-pstore.service >/dev/null

# Without a network the condition exits 1 to 254, a skip for ExecCondition, and
# 0 with one.
[ -z "$(unit_complaints archlinux-keyring-wkd-sync.service)" ]
read -ra condition <<<"$(sed -n 's/^ExecCondition=//p' "${MNT}/etc/systemd/system/archlinux-keyring-wkd-sync.service.d/online.conf")"
status=0
unshare --net arch-chroot "$MNT" "${condition[@]}" || status=$?
[ "$status" -ge 1 ] && [ "$status" -le 254 ]
arch-chroot "$MNT" "${condition[@]}"

# Each file read back by its own tool: sysctl, systemd, udev and tmpfiles
# silently skip what they cannot parse.

[ -f "${MNT}/etc/sudoers.d/20-pwfeedback" ]
arch-chroot "$MNT" pacman-conf Color | grep -qx Color

sysctl_keys_exist "${MNT}/etc/sysctl.d/99-arch-os-memory.conf"
sysctl_keys_exist "${MNT}/etc/sysctl.d/99-arch-os-network.conf"

# makepkg's own loader, which sources the drop-ins as a build does.
# shellcheck disable=SC2016  # expanded inside the chroot
arch-chroot "$MNT" bash -c '
    source /usr/share/makepkg/util/config.sh
    load_makepkg_config
    [[ " ${OPTIONS[*]} " == *" !debug "* && $MAKEFLAGS == "--jobs=$(nproc)" ]]
'

for config in user journald; do
    systemd-analyze --root="$MNT" cat-config "systemd/${config}.conf" |
        grep -q "^# .*/${config}\.conf\.d/10-arch-os\.conf$"
done

# --no-style: a style rule of a newer systemd fails nothing that works.
udevadm verify --resolve-names=never --no-style --no-summary \
    "${MNT}/etc/udev/rules.d/60-arch-os-ioschedulers.rules" \
    "${MNT}/etc/udev/rules.d/70-arch-os-usb-writeback.rules"

# --dry-run: the line writes to /sys, which here is the live system's.
systemd-tmpfiles --dry-run --create "${MNT}/etc/tmpfiles.d/arch-os-hugepages.conf"
