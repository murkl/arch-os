##############################################################################
# CONFIG | Region, swap, timers and tuning
##############################################################################

# Set timezone (ln also links a missing zone, which silently means UTC)
if [ ! -f "${MNT}/usr/share/zoneinfo/${ARCH_OS_TIMEZONE}" ]; then
    log_fail "unknown time zone ${ARCH_OS_TIMEZONE}"
    exit 1
fi
arch-chroot "$MNT" ln -sf "/usr/share/zoneinfo/${ARCH_OS_TIMEZONE}" /etc/localtime
arch-chroot "$MNT" hwclock --systohc

# Set Wi-Fi country of the time zone, without one the radio allows the fewest
# channels. Appended, the last assignment wins.
# https://wiki.archlinux.org/title/Network_configuration/Wireless#Respecting_the_regulatory_domain
regdom="${MNT}/etc/conf.d/wireless-regdom"
country="$(awk -F'\t' -v zone="$ARCH_OS_TIMEZONE" '
    $3 == zone { print $1 }
' "${MNT}/usr/share/zoneinfo/zone.tab")"
if [ ! -f "$regdom" ]; then
    log_info "no wireless-regdb, skipping the regulatory domain"
elif [ -z "$country" ] || ! grep -qxF "#WIRELESS_REGDOM=\"${country}\"" "$regdom"; then
    log_info "no regulatory domain for ${ARCH_OS_TIMEZONE}, keeping the world domain"
else
    echo "WIRELESS_REGDOM=\"${country}\"" >>"$regdom"
fi

# ----------------------------------------------------------------------------

# Set language
echo "LANG=${ARCH_OS_LOCALE_LANG}.UTF-8" >"${MNT}/etc/locale.conf"

# Set locales (edited in place, locale-gen reads no other file)
# https://wiki.archlinux.org/title/Locale
for locale in "$ARCH_OS_LOCALE_LANG" en_US; do
    sed -i -E "s/^#(${locale}(\.UTF-8)? UTF-8)/\1/" "${MNT}/etc/locale.gen"
done
arch-chroot "$MNT" locale-gen

# Check locale (locale-gen also succeeds if it generates nothing)
locales="$(arch-chroot "$MNT" locale -a)"
if ! grep -qxF "${ARCH_OS_LOCALE_LANG}.utf8" <<<"$locales"; then
    log_fail "the locale ${ARCH_OS_LOCALE_LANG}.UTF-8 was not generated"
    exit 1
fi

# ----------------------------------------------------------------------------

# Create zram config (swap, https://wiki.archlinux.org/title/Zram)
mkdir -p "${MNT}/etc/systemd/zram-generator.conf.d"
{
    echo '# Written by Arch OS.'
    echo '[zram0]'
    echo 'zram-size = min(ram / 2, 8192)'
    echo 'compression-algorithm = zstd'
} >"${MNT}/etc/systemd/zram-generator.conf.d/10-arch-os.conf"

# Set swap parameters for zram
{
    echo '# Written by Arch OS.'
    echo 'vm.swappiness = 180'
    echo 'vm.watermark_boost_factor = 0'
    echo 'vm.watermark_scale_factor = 125'
    echo 'vm.page-cluster = 0'
} >"${MNT}/etc/sysctl.d/99-vm-zram-parameters.conf"

# ----------------------------------------------------------------------------

# Skip the weekly key refresh offline instead of failing it
skip_offline archlinux-keyring-wkd-sync.service

# Enable services
arch-chroot "$MNT" systemctl enable fstrim.timer              # SSD support
arch-chroot "$MNT" systemctl enable systemd-timesyncd.service # Sync time from internet
arch-chroot "$MNT" systemctl enable btrfs-scrub@-.timer       # Find a failing disk monthly (- is /)
arch-chroot "$MNT" systemctl enable paccache.timer            # Keep 3 versions per package
arch-chroot "$MNT" systemctl enable systemd-pstore.service    # Move crash logs off the firmware

# ----------------------------------------------------------------------------

# Arch OS tweaks (docs/REFERENCE.md#tuning)

# Add password feedback
{
    echo '# Written by Arch OS.'
    echo 'Defaults pwfeedback'
} | sudoers_rule 20-pwfeedback

# Configure pacman colors, eyecandy
{
    echo '# Written by Arch OS. Included from /etc/pacman.conf.'
    echo '[options]'
    echo 'Color'
    echo 'ILoveCandy'
} | pacman_include arch-os-options.conf

# Disable debug packages when using makepkg (the compiler flags stay Arch's)
mkdir -p "${MNT}/etc/makepkg.conf.d"
# shellcheck disable=SC2016
{
    echo '# Written by Arch OS.'
    echo 'OPTIONS+=(!debug)'
    echo 'MAKEFLAGS="--jobs=$(nproc)"'
} >"${MNT}/etc/makepkg.conf.d/arch-os.conf"

# Set memory parameters (https://wiki.archlinux.org/title/Sysctl)
{
    echo '# Written by Arch OS.'
    echo 'vm.dirty_bytes = 268435456'
    echo 'vm.dirty_background_bytes = 67108864'
    echo 'vm.vfs_cache_pressure = 50'
} >"${MNT}/etc/sysctl.d/99-arch-os-memory.conf"

# Set network parameters (bbr judges a path by its delay, cubic backs off at the
# first lost packet)
# https://wiki.archlinux.org/title/Sysctl#TCP_congestion_algorithm
{
    echo '# Written by Arch OS.'
    echo 'net.core.default_qdisc = fq'
    echo 'net.ipv4.tcp_congestion_control = bbr'
    echo 'net.ipv4.tcp_mtu_probing = 1'
} >"${MNT}/etc/sysctl.d/99-arch-os-network.conf"

# Set huge pages (without stalling a program to compact memory)
# https://docs.kernel.org/admin-guide/mm/transhuge.html
mkdir -p "${MNT}/etc/tmpfiles.d"
{
    echo '# Written by Arch OS.'
    echo 'w! /sys/kernel/mm/transparent_hugepage/defrag - - - - defer+madvise'
} >"${MNT}/etc/tmpfiles.d/arch-os-hugepages.conf"

# Reduce shutdown timeout (user services only, a system service may still write)
mkdir -p "${MNT}/etc/systemd/user.conf.d"
{
    echo '# Written by Arch OS.'
    echo '[Manager]'
    echo 'DefaultTimeoutStopSec=15s'
} >"${MNT}/etc/systemd/user.conf.d/10-arch-os.conf"

# Limit journal size
mkdir -p "${MNT}/etc/systemd/journald.conf.d"
{
    echo '# Written by Arch OS.'
    echo '[Journal]'
    echo 'SystemMaxUse=200M'
} >"${MNT}/etc/systemd/journald.conf.d/10-arch-os.conf"

# Set I/O scheduler of spinning disks (the rest keeps the kernel's choice)
# https://wiki.archlinux.org/title/Improving_performance#Changing_I/O_scheduler
mkdir -p "${MNT}/etc/udev/rules.d"
{
    echo '# Written by Arch OS.'
    printf '%s, ' 'ACTION=="add|change"' 'KERNEL=="sd[a-z]*"' 'ATTR{queue/rotational}=="1"'
    echo 'ATTR{queue/scheduler}="bfq"'
} >"${MNT}/etc/udev/rules.d/60-arch-os-ioschedulers.rules"

# Limit write cache of USB drives, a copy runs at their pace instead of into
# memory. By SUBSYSTEMS, ata_id reports a SATA disk in an enclosure as ata.
# https://docs.kernel.org/admin-guide/abi-testing.html#abi-sys-class-bdi-bdi-strict-limit
{
    echo '# Written by Arch OS.'
    printf '%s, ' 'ACTION=="add|change"' 'SUBSYSTEM=="block"' 'ENV{DEVTYPE}=="disk"'
    printf '%s, ' 'SUBSYSTEMS=="usb"' 'ATTR{bdi/strict_limit}="1"'
    echo 'ATTR{bdi/max_ratio}="10"'
} >"${MNT}/etc/udev/rules.d/70-arch-os-usb-writeback.rules"
