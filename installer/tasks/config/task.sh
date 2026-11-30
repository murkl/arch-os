# ln also links a missing zone, and a dangling link silently means UTC.
if [ ! -f "${MNT}/usr/share/zoneinfo/${ARCH_OS_TIMEZONE}" ]; then
    echo "unknown time zone ${ARCH_OS_TIMEZONE}" >&2
    exit 1
fi
run arch-chroot "$MNT" ln -sf "/usr/share/zoneinfo/${ARCH_OS_TIMEZONE}" /etc/localtime
run arch-chroot "$MNT" hwclock --systohc

# Without a country the radio keeps the world domain, which allows the fewest
# channels. The time zone names the country, and set-wireless-regdom sources
# this file, so the appended line wins.
# https://wiki.archlinux.org/title/Network_configuration/Wireless#Respecting_the_regulatory_domain
regdom="${MNT}/etc/conf.d/wireless-regdom"
country="$(awk -F'\t' -v zone="$ARCH_OS_TIMEZONE" '$3 == zone { print $1 }' "${MNT}/usr/share/zoneinfo/zone.tab")"
if [ ! -f "$regdom" ]; then
    echo "no wireless-regdb, skipping the regulatory domain"
elif [ -z "$country" ] || ! grep -qxF "#WIRELESS_REGDOM=\"${country}\"" "$regdom"; then
    echo "no regulatory domain for ${ARCH_OS_TIMEZONE}, keeping the world domain"
else
    printf 'WIRELESS_REGDOM="%s"\n' "$country" | write_file -a "$regdom"
fi

render "$(where)/locale.conf" LOCALE="$ARCH_OS_LOCALE_LANG" | write_file "${MNT}/etc/locale.conf"

# The chosen locale and en_US, UTF-8 only. Edited in place, since locale-gen
# reads no other file. https://wiki.archlinux.org/title/Locale
for locale in "$ARCH_OS_LOCALE_LANG" en_US; do
    run sed -i -E "s/^#(${locale}(\.UTF-8)? UTF-8)/\1/" "${MNT}/etc/locale.gen"
done
run arch-chroot "$MNT" locale-gen

# locale-gen also succeeds when it generates nothing.
locales="$(arch-chroot "$MNT" locale -a)"
if ! grep -qxF "${ARCH_OS_LOCALE_LANG}.utf8" <<<"$locales"; then
    echo "the locale ${ARCH_OS_LOCALE_LANG}.UTF-8 was not generated" >&2
    exit 1
fi

# https://wiki.archlinux.org/title/Zram
run mkdir -p "${MNT}/etc/systemd/zram-generator.conf.d"
render "$(where)/zram-generator.conf" | write_file "${MNT}/etc/systemd/zram-generator.conf.d/10-arch-os.conf"
render "$(where)/99-vm-zram-parameters.conf" | write_file "${MNT}/etc/sysctl.d/99-vm-zram-parameters.conf"

run arch-chroot "$MNT" systemctl enable fstrim.timer

# archlinux-keyring enables a weekly refresh that asks archlinux.org for every
# key. Offline it is skipped instead of failed.
run mkdir -p "${MNT}/etc/systemd/system/archlinux-keyring-wkd-sync.service.d"
render "$(where)/online.conf" | write_file "${MNT}/etc/systemd/system/archlinux-keyring-wkd-sync.service.d/online.conf"
run arch-chroot "$MNT" systemctl enable systemd-timesyncd.service

# A monthly scrub finds a failing disk before a file read does. `-` is / escaped
# as a unit name.
# https://wiki.archlinux.org/title/Btrfs#Scrub
run arch-chroot "$MNT" systemctl enable btrfs-scrub@-.timer

# The weekly cleanup keeps three versions of each installed package.
# https://wiki.archlinux.org/title/Pacman#Cleaning_the_package_cache
run arch-chroot "$MNT" systemctl enable paccache.timer

# Moves crash logs from the firmware's small pstore to /var/lib/systemd/pstore,
# as systemd's preset does. The ISO and the Recovery leave them for this system.
run arch-chroot "$MNT" systemctl enable systemd-pstore.service

# Tuning, settings only: docs/REFERENCE.md#tuning

# Asterisks while typing a sudo password, so the terminal does not look frozen.
render "$(where)/20-pwfeedback" | sudoers_rule 20-pwfeedback

# pacman ships Color off.
pacman_include "$(where)/arch-os-options.conf"

# No debug packages from AUR builds. The compiler flags stay Arch's.
run mkdir -p "${MNT}/etc/makepkg.conf.d"
render "$(where)/makepkg.conf" | write_file "${MNT}/etc/makepkg.conf.d/arch-os.conf"

# https://wiki.archlinux.org/title/Sysctl
render "$(where)/99-arch-os-memory.conf" | write_file "${MNT}/etc/sysctl.d/99-arch-os-memory.conf"

# bbr judges a path by its delay, where cubic backs off at the first lost packet.
# https://wiki.archlinux.org/title/Sysctl#TCP_congestion_algorithm
render "$(where)/99-arch-os-network.conf" | write_file "${MNT}/etc/sysctl.d/99-arch-os-network.conf"

# Huge pages without stalling a program to compact memory.
# https://docs.kernel.org/admin-guide/mm/transhuge.html
run mkdir -p "${MNT}/etc/tmpfiles.d"
render "$(where)/arch-os-hugepages.conf" | write_file "${MNT}/etc/tmpfiles.d/arch-os-hugepages.conf"

# User services only: a system service may still be writing.
run mkdir -p "${MNT}/etc/systemd/user.conf.d"
render "$(where)/manager.conf" | write_file "${MNT}/etc/systemd/user.conf.d/10-arch-os.conf"

run mkdir -p "${MNT}/etc/systemd/journald.conf.d"
render "$(where)/journald.conf" | write_file "${MNT}/etc/systemd/journald.conf.d/10-arch-os.conf"

# bfq for a spinning disk only. NVMe and the rest keep the kernel's choice.
# https://wiki.archlinux.org/title/Improving_performance#Changing_I/O_scheduler
run mkdir -p "${MNT}/etc/udev/rules.d"
render "$(where)/60-arch-os-ioschedulers.rules" | write_file "${MNT}/etc/udev/rules.d/60-arch-os-ioschedulers.rules"

# A USB drive gets a tenth of the dirty limit, so a copy runs at its pace
# instead of into memory. By SUBSYSTEMS, since ata_id reports a SATA disk in
# an enclosure as ID_BUS=ata.
# https://docs.kernel.org/admin-guide/abi-testing.html#abi-sys-class-bdi-bdi-strict-limit
render "$(where)/70-arch-os-usb-writeback.rules" | write_file "${MNT}/etc/udev/rules.d/70-arch-os-usb-writeback.rules"
