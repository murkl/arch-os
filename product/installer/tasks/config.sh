# ln also links a missing zone, and a dangling link silently means UTC.
if [ ! -f "${MNT}/usr/share/zoneinfo/${ARCH_OS_TIMEZONE}" ]; then
    echo "unknown time zone ${ARCH_OS_TIMEZONE}" >&2
    exit 1
fi
arch-chroot "$MNT" ln -sf "/usr/share/zoneinfo/${ARCH_OS_TIMEZONE}" /etc/localtime
arch-chroot "$MNT" hwclock --systohc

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
    printf 'WIRELESS_REGDOM="%s"\n' "$country" >>"$regdom"
fi

cat >"${MNT}/etc/locale.conf" <<EOF
LANG=${ARCH_OS_LOCALE_LANG}.UTF-8
EOF

# The chosen locale and en_US, UTF-8 only. Edited in place, since locale-gen
# reads no other file. https://wiki.archlinux.org/title/Locale
for locale in "$ARCH_OS_LOCALE_LANG" en_US; do
    sed -i -E "s/^#(${locale}(\.UTF-8)? UTF-8)/\1/" "${MNT}/etc/locale.gen"
done
arch-chroot "$MNT" locale-gen

# locale-gen also succeeds when it generates nothing.
locales="$(arch-chroot "$MNT" locale -a)"
if ! grep -qxF "${ARCH_OS_LOCALE_LANG}.utf8" <<<"$locales"; then
    echo "the locale ${ARCH_OS_LOCALE_LANG}.UTF-8 was not generated" >&2
    exit 1
fi

# https://wiki.archlinux.org/title/Zram
mkdir -p "${MNT}/etc/systemd/zram-generator.conf.d"
cat >"${MNT}/etc/systemd/zram-generator.conf.d/10-arch-os.conf" <<'EOF'
# Written by Arch OS.
[zram0]
zram-size = min(ram / 2, 8192)
compression-algorithm = zstd
EOF
cat >"${MNT}/etc/sysctl.d/99-vm-zram-parameters.conf" <<'EOF'
# Written by Arch OS.
vm.swappiness = 180
vm.watermark_boost_factor = 0
vm.watermark_scale_factor = 125
vm.page-cluster = 0
EOF

arch-chroot "$MNT" systemctl enable fstrim.timer

# archlinux-keyring enables a weekly refresh that asks archlinux.org for every
# key. Offline it is skipped instead of failed.
skip_offline archlinux-keyring-wkd-sync.service
arch-chroot "$MNT" systemctl enable systemd-timesyncd.service

# A monthly scrub finds a failing disk before a file read does. `-` is / escaped
# as a unit name.
# https://wiki.archlinux.org/title/Btrfs#Scrub
arch-chroot "$MNT" systemctl enable btrfs-scrub@-.timer

# The weekly cleanup keeps three versions of each installed package.
# https://wiki.archlinux.org/title/Pacman#Cleaning_the_package_cache
arch-chroot "$MNT" systemctl enable paccache.timer

# Moves crash logs from the firmware's small pstore to /var/lib/systemd/pstore,
# as systemd's preset does. The ISO and the Recovery leave them for this system.
arch-chroot "$MNT" systemctl enable systemd-pstore.service

# Tuning, settings only: docs/REFERENCE.md#tuning

# Asterisks while typing a sudo password, so the terminal does not look frozen.
sudoers_rule 20-pwfeedback <<'EOF'
# Written by Arch OS.
Defaults pwfeedback
EOF

# pacman ships Color off.
pacman_include arch-os-options.conf <<'EOF'
# Written by Arch OS. Included from /etc/pacman.conf.
[options]
Color
ILoveCandy
EOF

# No debug packages from AUR builds. The compiler flags stay Arch's.
mkdir -p "${MNT}/etc/makepkg.conf.d"
cat >"${MNT}/etc/makepkg.conf.d/arch-os.conf" <<'EOF'
# Written by Arch OS.
OPTIONS+=(!debug)
MAKEFLAGS="--jobs=$(nproc)"
EOF

# https://wiki.archlinux.org/title/Sysctl
cat >"${MNT}/etc/sysctl.d/99-arch-os-memory.conf" <<'EOF'
# Written by Arch OS.
vm.dirty_bytes = 268435456
vm.dirty_background_bytes = 67108864
vm.vfs_cache_pressure = 50
EOF

# bbr judges a path by its delay, where cubic backs off at the first lost packet.
# https://wiki.archlinux.org/title/Sysctl#TCP_congestion_algorithm
cat >"${MNT}/etc/sysctl.d/99-arch-os-network.conf" <<'EOF'
# Written by Arch OS.
net.core.default_qdisc = fq
net.ipv4.tcp_congestion_control = bbr
net.ipv4.tcp_mtu_probing = 1
EOF

# Huge pages without stalling a program to compact memory.
# https://docs.kernel.org/admin-guide/mm/transhuge.html
mkdir -p "${MNT}/etc/tmpfiles.d"
cat >"${MNT}/etc/tmpfiles.d/arch-os-hugepages.conf" <<'EOF'
# Written by Arch OS.
w! /sys/kernel/mm/transparent_hugepage/defrag - - - - defer+madvise
EOF

# User services only: a system service may still be writing.
mkdir -p "${MNT}/etc/systemd/user.conf.d"
cat >"${MNT}/etc/systemd/user.conf.d/10-arch-os.conf" <<'EOF'
# Written by Arch OS.
[Manager]
DefaultTimeoutStopSec=15s
EOF

mkdir -p "${MNT}/etc/systemd/journald.conf.d"
cat >"${MNT}/etc/systemd/journald.conf.d/10-arch-os.conf" <<'EOF'
# Written by Arch OS.
[Journal]
SystemMaxUse=200M
EOF

# bfq for a spinning disk only. NVMe and the rest keep the kernel's choice.
# https://wiki.archlinux.org/title/Improving_performance#Changing_I/O_scheduler
mkdir -p "${MNT}/etc/udev/rules.d"
cat >"${MNT}/etc/udev/rules.d/60-arch-os-ioschedulers.rules" <<'EOF'
# Written by Arch OS.
ACTION=="add|change", KERNEL=="sd[a-z]*", ATTR{queue/rotational}=="1", ATTR{queue/scheduler}="bfq"
EOF

# A USB drive gets a tenth of the dirty limit, so a copy runs at its pace
# instead of into memory. By SUBSYSTEMS, since ata_id reports a SATA disk in
# an enclosure as ID_BUS=ata.
# https://docs.kernel.org/admin-guide/abi-testing.html#abi-sys-class-bdi-bdi-strict-limit
cat >"${MNT}/etc/udev/rules.d/70-arch-os-usb-writeback.rules" <<'EOF'
# Written by Arch OS.
ACTION=="add|change", SUBSYSTEM=="block", ENV{DEVTYPE}=="disk", SUBSYSTEMS=="usb", ATTR{bdi/strict_limit}="1", ATTR{bdi/max_ratio}="10"
EOF
