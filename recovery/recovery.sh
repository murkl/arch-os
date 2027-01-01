# shellcheck shell=bash
# The Recovery's functions, sourced before each of its scripts. Defines and
# exports, runs nothing on load: docs/CONTRIBUTING.md#scripts

dry_run() { [ "$DRY_RUN" = "true" ]; }

is_root() { [ "$(id -u)" -eq 0 ]; }

# Treats the named exit codes of the previous command as success: `grep x file || allow 1`.
allow() {
    local status=$?
    for code; do
        if [ "$status" -eq "$code" ]; then return 0; fi
    done
    return "$status"
}

# Every outbound request goes through here. A transfer below 1 KiB/s for a
# minute fails, since a stalled connection stays open without an end.
fetch_url() {
    curl -Lf --proto '=https' --proto-redir '=https' --tlsv1.2 --connect-timeout 10 \
        --speed-limit 1024 --speed-time 60 "$@"
}

# ////////////////////////////////////////////////////////////////////////////
# THE FILES
# ////////////////////////////////////////////////////////////////////////////

# What lies beside this script.
module_data() { printf '%s/data' "$(dirname "${BASH_SOURCE[0]}")"; }

# What tasks copy into the new system, and the tables lists are read from.
installer_data() { printf '%s/../installer/data' "$(dirname "${BASH_SOURCE[0]}")"; }

# ////////////////////////////////////////////////////////////////////////////
# THE ERRORS
# ////////////////////////////////////////////////////////////////////////////

# Exit codes described under errors: in recovery.yaml. Task and action codes start at 10.
export EXIT_OFFLINE=3
export EXIT_UNREACHABLE=4 # online, GitHub unreachable

# ////////////////////////////////////////////////////////////////////////////
# THE RELEASE
# ////////////////////////////////////////////////////////////////////////////

REPO="murkl/arch-os"

releases_json() { fetch_url -sS --max-time 20 "https://api.github.com/repos/${REPO}/releases?per_page=100"; }

# URL and sha256 of each asset ending in $1, from releases JSON on stdin. Assets
# published before GitHub kept digests leave the sha256 empty.
asset_in() {
    jq -r --arg suffix "$1" '.[] | .assets[]? | select(.browser_download_url | endswith($suffix))
        | "\(.browser_download_url) \(.digest // "" | ltrimstr("sha256:"))"'
}

# Semver order: 2.1.0-dev before 2.1.0.
newer() {
    local release1="${1%%-*}" release2="${2%%-*}"
    if [ "$release1" != "$release2" ]; then
        [ "$(printf '%s\n%s\n' "$release1" "$release2" | sort -V | tail -n1)" = "$release1" ]
    elif [ "$1" = "$release1" ]; then
        [ "$2" != "$release2" ]
    else
        [ "$2" != "$release2" ] && [ "$1" != "$2" ] &&
            [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n1)" = "$1" ]
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# THE NETWORK
# ////////////////////////////////////////////////////////////////////////////

# HTTPS rather than ping, which a captive portal answers too. A mirror run by
# Arch, since installing needs a mirror and archlinux.org can be down while the
# mirrors serve. Online under --dry-run, which needs no network.
check_online() {
    dry_run && return 0
    fetch_url -sI --connect-timeout 5 --max-time 10 https://geo.mirror.pkgbuild.com >/dev/null
}

has_wifi_card() { compgen -G '/sys/class/ieee80211/*' >/dev/null; }

# iwd is read over D-Bus, the interface it keeps, since iwctl prints tables for
# people. https://git.kernel.org/pub/scm/network/wireless/iwd.git/tree/doc
IWD=net.connman.iwd

# Every object of iwd by path, each interface with its properties.
iwd_objects() { busctl --json=short call "$IWD" / org.freedesktop.DBus.ObjectManager GetManagedObjects; }

# The Wi-Fi station as path, tab, name, or nothing.
iwd_station() {
    local station=""
    has_wifi_card || return 0
    if on_live_image && ! systemctl is-active -q iwd; then
        systemctl start iwd
    fi
    for _ in $(seq 10); do
        station="$(iwd_objects | jq -r --arg iwd "$IWD" 'first(.data[0] | to_entries[]
            | select(.value | has("\($iwd).Station"))
            | "\(.key)\t\(.value["\($iwd).Device"].Name.data)")')"
        [ -n "$station" ] && break
        sleep 0.5 # a fresh iwd lists the card only after a moment
    done
    printf '%s' "$station"
}

# The station's name, as iwctl takes it.
wifi_station() { iwd_station | cut -f2; }

# DHCP completes a few seconds after joining.
wifi_online() {
    for _ in $(seq 6); do
        check_online && return 0
        sleep 2
    done
    return 1
}

# Without --dont-ask, iwctl prompts for a passphrase on the runtime's terminal.
join_wifi() {
    iwctl --dont-ask station "$(wifi_station)" connect "$ARCH_OS_WIFI_SSID"
    wifi_online || true
}

# The only secret on a command line: without an agent, iwctl takes it no other
# way. A wrong passphrase shows as no address.
join_wifi_with_passphrase() {
    iwctl --passphrase "$ARCH_OS_WIFI_PASSPHRASE" station "$(wifi_station)" connect "$ARCH_OS_WIFI_SSID" || exit 10
    wifi_online || exit 10
}

# ////////////////////////////////////////////////////////////////////////////
# THE LIVE IMAGE
# ////////////////////////////////////////////////////////////////////////////

# The archiso mount or the kernel parameter, either suffices.
on_live_image() {
    [ -d /run/archiso ] || grep -qs archisobasedir /proc/cmdline
}

# Another distribution's archiso image is not Arch.
on_arch_live_image() {
    on_live_image && grep -qs '^ID=arch$' /etc/os-release
}

# The disk the live system runs from, also via Ventoy, which maps the image from
# a partition. No module writes to it.
live_disk() {
    local device
    lsblk -nro PATH,MOUNTPOINT | awk '$2 ~ /^\/run\/archiso/ { print $1 }' |
        while read -r device; do
            lsblk -nrso PATH,TYPE "$device"
        done | awk '!found && $2 == "disk" { print $1; found = 1 }'
}

# ////////////////////////////////////////////////////////////////////////////
# THE SYSTEM ON THE DISK
# ////////////////////////////////////////////////////////////////////////////

# Root of the system the Installer builds and the Recovery repairs.
export MNT=/mnt

# The only kernel Arch OS installs, and the one the Recovery restores.
export KERNEL=linux-zen

# Partition $2 of disk $1. A disk name ending in a digit takes a p: nvme0n1p1.
part_of() {
    local sep=""
    [[ "$1" =~ [0-9]$ ]] && sep="p"
    printf '%s%s%s' "$1" "$sep" "$2"
}
boot_partition() { part_of "$1" 1; }
system_partition() { part_of "$1" 2; }
recovery_partition() { part_of "$1" 3; }

# The btrfs layout: docs/REFERENCE.md
export BTRFS_OPTS="noatime,compress=zstd:1"

btrfs_subvolumes() {
    printf '%s\t%s\n' \
        @ / \
        @home /home \
        @snapshots /.snapshots \
        @log /var/log \
        @cache /var/cache \
        @tmp /var/tmp
}

# ─── The boot entries ──────────────────────────────────────────────────────
#
# Written by the Installer, restored by the Recovery. Each entry gets BOOT_TRIES
# tries before the next: docs/REFERENCE.md#fallback

export BOOT_TRIES=3

# Outside EFI/Linux: systemd-boot lists UKIs there on its own, beside the entries
# that count tries.
export UKI_DIR=/boot/EFI/arch-os

# Boot images of kind $1, uki or image, main before fallback.
images_of() {
    if [ "$1" = uki ]; then
        printf '%s/arch-%s.efi\n%s/arch-%s-fallback.efi\n' "$UKI_DIR" "$KERNEL" "$UKI_DIR" "$KERNEL"
    else
        printf '/boot/initramfs-%s.img\n/boot/initramfs-%s-fallback.img\n' "$KERNEL" "$KERNEL"
    fi
}

# File $1 from stdin, written beside, flushed and renamed over, so the next boot
# reads the old file or the new one, never half. FAT has no journal to order the
# two.
replace() {
    cat >"${1}.new"
    sync "${1}.new"
    mv -f "${1}.new" "$1"
}

# mkinitcpio preset in the system at $1 for kind $2.
boot_preset() {
    local preset="$1/etc/mkinitcpio.d/${KERNEL}.preset" images
    mapfile -t images < <(images_of "$2")
    if [ "$2" = uki ]; then
        replace "$preset" <<EOF
# Written by Arch OS. The kernel on the encrypted root, since every rebuilt UKI
# is signed: on the EFI partition anyone could swap it.
ALL_kver="/var/lib/arch-os/vmlinuz-${KERNEL}"
ALL_cmdline="/etc/kernel/cmdline"
PRESETS=('default' 'fallback')
default_uki="${images[0]}"
fallback_uki="${images[1]}"
fallback_options="-S autodetect"
EOF
    else
        replace "$preset" <<EOF
# Written by Arch OS.
ALL_kver="/boot/vmlinuz-${KERNEL}"
PRESETS=('default' 'fallback')
default_image="${images[0]}"
fallback_image="${images[1]}"
fallback_options="-S autodetect"
EOF
    fi
}

# The kernel image mkinitcpio builds kernel $2 of the system at $1 from: its
# preset's ALL_kver, else /boot, as mkinitcpio's own preset has it.
kernel_image() {
    local preset="$1/etc/mkinitcpio.d/$2.preset" kver=""
    [ ! -f "$preset" ] || kver="$(sed -n 's|^ALL_kver="\(/[^"]*\)"$|\1|p' "$preset")"
    printf '%s' "${kver:-/boot/vmlinuz-$2}"
}

# Boot entries, loader.conf and the boot-tries unit in the system at $1 for kind
# $2, with command line $3 for kind image. Each new entry is in place before the
# old one goes.
boot_entries() {
    local root="$1" kind="$2" cmdline="$3" entries images file old i
    local -a names=(main main-fallback) titles=("Arch OS" "Arch OS (fallback)") keys=(arch arch-fallback)
    entries="${root}/boot/loader/entries"
    mapfile -t images < <(images_of "$kind")
    mkdir -p "$entries" "${root}/usr/local/lib/arch-os" "${root}/etc/systemd/system"

    for i in 0 1; do
        file="${entries}/${names[i]}+${BOOT_TRIES}.conf"
        {
            cat <<EOF
# Written by Arch OS. The +N in the file name counts the tries left.
title   ${titles[i]}
# Sorts before the Recovery, which sorts by its os-release ID.
sort-key ${keys[i]}
EOF
            if [ "$kind" = uki ]; then
                echo "uki     ${images[i]#/boot}"
            else
                echo "linux   /vmlinuz-${KERNEL}"
                echo "initrd  /${images[i]#/boot/}"
                echo "options ${cmdline}"
            fi
        } | replace "$file"
        for old in "${entries}/${names[i]}.conf" "${entries}/${names[i]}+"*.conf; do
            [ "$old" = "$file" ] || rm -f "$old"
        done
    done

    replace "${root}/boot/loader/loader.conf" <<'EOF'
# Written by Arch OS.
console-mode auto
# The menu stays hidden, systemd-boot's default. Holding space at start shows
# it, for the fallback entry and the Recovery.
# No default: entries sort as system, fallback, Recovery, and one out of tries
# sorts last. A default starts regardless of its tries.
# An editable command line opens a root shell through init=/bin/sh, past the
# password and Secure Boot. Other parameters are a Recovery job.
editor no
EOF
    replace "${root}/usr/local/lib/arch-os/boot-tries.sh" <"$(module_data)/boot-tries.sh"
    chmod 755 "${root}/usr/local/lib/arch-os/boot-tries.sh"
    replace "${root}/etc/systemd/system/arch-os-boot-tries.service" <<EOF
# Written by Arch OS. After a good start, every entry gets its tries back, not
# only the one booted.
[Unit]
Description=Arch OS boot entries given their tries again
Documentation=https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/
DefaultDependencies=no
Requires=boot-complete.target
After=local-fs.target boot-complete.target systemd-bless-boot.service
Conflicts=shutdown.target
Before=shutdown.target

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/local/lib/arch-os/boot-tries.sh /boot ${BOOT_TRIES}

[Install]
WantedBy=basic.target
EOF
    arch-chroot "$root" systemctl enable arch-os-boot-tries.service
}

# The firmware's variables, each value after four attribute bytes.
export EFIVARS=/sys/firmware/efi/efivars

# A LoaderEntryDefault left by an earlier system boots however often it fails
# and defeats the tries.
clear_loader_default() {
    [ -e "${EFIVARS}/LoaderEntryDefault-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f" ] || return 0
    bootctl set-default '' || echo "firmware default boot entry not cleared" >&2
}

# Logs and kills what still holds the target. -R, never -A, which reaches beyond
# the target and would unmount the rollback's snapshots. fuser -M, since a
# target that is no mount point resolves to the live system.
unmount_target() {
    mountpoint -q "$MNT" || return 0
    umount -R "$MNT" && return 0

    echo "target busy, held by:"
    fuser -Mvm "$MNT" || true
    fuser -Mkm "$MNT" || true
    sleep 2 # the kernel releases the files with a delay

    umount -R "$MNT"
}

# On the terminal the runtime hands over, with HOME, which a service lacks. The
# shell's exit status is the user's, not a failure.
open_shell() {
    clear
    echo "Shell in ${MNT}."
    echo "Type exit to leave."
    echo
    HOME=/root arch-chroot "$MNT" || true
}

# ////////////////////////////////////////////////////////////////////////////
# REGION
# ////////////////////////////////////////////////////////////////////////////

# Column $1 of data/languages for locale $2: its own row, else its language's.
# Keyboard, font and time zone come from there, not from the locale's shape:
# de_CH is not de.
language_field() {
    awk -v col="$1" -v locale="${2%%.*}" '
        BEGIN { lang = locale; sub(/_.*/, "", lang) }
        /^#/ || NF == 0 { next }
        $1 == locale { hit = $0; exit }
        $1 == lang && fallback == "" { fallback = $0 }
        END { split(hit != "" ? hit : fallback, f); print f[col] }
    ' "$(installer_data)/languages"
}

# ////////////////////////////////////////////////////////////////////////////
# THE TARGET SYSTEM
# ////////////////////////////////////////////////////////////////////////////

# Mapper name of the unlocked disk.
export CRYPT=recovery

# btrfs top level for rollbacks. Outside MNT, so no chroot sees it and
# unmounting MNT keeps it.
export BTRFS_TOP=/run/arch-os-recovery

# The system partition if it is LUKS or btrfs labeled BTRFS. -r keeps an empty
# column.
target_partition() {
    local part
    part="$(system_partition "$ARCH_OS_RECOVERY_DISK")"
    lsblk -dnro FSTYPE,LABEL "$part" 2>/dev/null | awk -F'[ ]' -v part="$part" '
        $1 == "crypto_LUKS" || ($1 == "btrfs" && $2 == "BTRFS") { print part }'
}

target_device() {
    if [ "$ARCH_OS_RECOVERY_ENCRYPTED" = "true" ]; then
        printf '/dev/mapper/%s' "$CRYPT"
    else
        target_partition
    fi
}

# Without -d, an unlocked LUKS partition reports the btrfs inside.
fstype() { lsblk -dno FSTYPE "$1" 2>/dev/null || true; }

# Mounted by the Installer's layout, @ first, then /boot. Not by fstab, which
# may be broken.
mount_target() {
    local device subvolume path
    device="$(target_device)"
    while IFS=$'\t' read -r subvolume path; do
        mount --mkdir -t btrfs -o "${BTRFS_OPTS},subvol=${subvolume}" "$device" "${MNT}${path%/}"
    done < <(btrfs_subvolumes)
    mount_esp "${MNT}/boot"
}

# The EFI partition, checked first as the system checks it at boot: a start
# broken during a write leaves FAT inconsistent, and a repair writes there.
# fsck.fat exits 1 for errors it fixed. A mount an interrupted run left goes
# first and is named, since fsck.fat looks for none and would write past the
# kernel. -w, since mount falls back to read-only where the partition is mounted
# so elsewhere.
mount_esp() {
    local esp
    esp="$(boot_partition "$ARCH_OS_RECOVERY_DISK")"
    if findmnt -no TARGET -S "$esp" >&2; then
        echo "unmounting the EFI partition ${esp} left mounted there" >&2
        umount -A "$esp"
    fi
    fsck.fat -a "$esp" || allow 1
    mount --mkdir -w -t vfat "$esp" "$1"
}

# A subvolume inside @, such as a machine or container image, is in no snapshot
# of it. Each moves from $1 to the same place in $2, which holds an empty
# directory or nothing. Never through a link, which resolves on the live system.
# Every place is checked before the first move, so a refusal changes nothing.
carry_subvolumes() {
    local to="${BTRFS_TOP}/$2" paths path place
    paths="$(btrfs subvolume list -o "${BTRFS_TOP}/$1" | sed 's/^ID [0-9]* gen [0-9]* top level [0-9]* path //')"
    [ -n "$paths" ] || return 0
    while read -r path; do
        place="${to}/${path#*/}"
        if [ "$(realpath -m "$place")" != "$place" ]; then
            echo "/${path#*/} is a subvolume, and ${2} has a link there" >&2
            return 1
        fi
        if [ -e "$place" ] && [ -z "$(find "$place" -maxdepth 0 -type d -empty)" ]; then
            echo "/${path#*/} is a subvolume, and ${2} holds something else there" >&2
            return 1
        fi
    done <<<"$paths"
    while read -r path; do
        place="${to}/${path#*/}"
        [ ! -e "$place" ] || rmdir "$place"
        mkdir -p "$(dirname "$place")"
        mv -T "${BTRFS_TOP}/${path}" "$place"
        echo "moved the subvolume /${path#*/} to ${2}"
    done <<<"$paths"
}

# Also closes what an earlier run left open. Unmounted first, since a mounted
# system cannot be locked.
close_target() {
    swapoff -a || true
    sync
    unmount_target
    if mountpoint -q "$BTRFS_TOP"; then
        umount -R "$BTRFS_TOP"
    fi
    if [ -e "/dev/mapper/${CRYPT}" ]; then
        cryptsetup close "$CRYPT"
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# THE RECOVERY UPDATE
# ////////////////////////////////////////////////////////////////////////////

# On the EFI partition, where systemd-boot lists it on its own.
export RECOVERY_EFI=/boot/EFI/Linux/arch-os-recovery.efi

# Booted from the Recovery partition of the disk it repairs: archisodevice names
# that partition's UUID.
on_recovery_partition() {
    local uuid
    uuid="$(sed -n 's/.*archisodevice=UUID=\([^ ]*\).*/\1/p' /proc/cmdline)"
    [ -n "$uuid" ] && [ -n "$ARCH_OS_RECOVERY_DISK" ] &&
        [ "$(blkid -p -s UUID -o value "$(recovery_partition "$ARCH_OS_RECOVERY_DISK")" 2>/dev/null)" = "$uuid" ]
}

# Version of the disk's Recovery where it boots: systemd-boot lists an image
# naming its partition's UUID. Nothing where an aborted update left them apart.
recovery_version() {
    local uuid esp mnt listed="" status=0
    uuid="$(blkid -p -s UUID -o value "$(recovery_partition "$ARCH_OS_RECOVERY_DISK")")" || return 0
    esp="$(boot_partition "$ARCH_OS_RECOVERY_DISK")"
    mnt="$({ findmnt -nro TARGET -S "$esp" || allow 1; } | awk '!found { print; found = 1 }')"
    if [ -n "$mnt" ]; then
        listed="$(bootctl --esp-path="$mnt" list --json=short)" || status=$?
    else
        mnt="$(mktemp -d)"
        if mount -o ro -t vfat "$esp" "$mnt"; then
            listed="$(bootctl --esp-path="$mnt" list --json=short)" || status=$?
            umount "$mnt"
        else
            status=1
        fi
        rmdir "$mnt"
    fi
    [ "$status" -eq 0 ] && [ -n "$uuid" ] || return 0
    jq -r --arg device "archisodevice=UUID=${uuid}( |\")" \
        'first(.[] | select(tostring | test($device)) | .version // empty) // empty' <<<"$listed"
}

# Newest stable Recovery of this major series in releases JSON on stdin: version,
# URL, sha256. Another series may expect another disk layout.
newest_recovery() {
    local series url digest version newest=""
    series="$(printf "%s" "$MODULE_VERSION" | cut -d. -f1)"
    while read -r url digest; do
        version="${url##*/arch-os-}"
        version="${version%-recovery-x86_64.tar}"
        [[ $version =~ ^${series}\.[0-9]+\.[0-9]+$ ]] && [ -n "$digest" ] || continue
        if [ -z "$newest" ] || newer "$version" "${newest%% *}"; then
            newest="${version} ${url} ${digest}"
        fi
    done < <(asset_in -recovery-x86_64.tar)
    [ -z "$newest" ] || printf '%s\n' "$newest"
}

# What an update installs, as newest_recovery prints it, or nothing: a newer one
# than the Recovery on the partition, the newest where the disk's does not boot.
recovery_update() {
    local found current
    found="$(newest_recovery)"
    [ -n "$found" ] || return 0
    if on_recovery_partition; then
        current="$MODULE_VERSION"
    else
        current="$(recovery_version)"
    fi
    if [ -n "$current" ] && ! newer "${found%% *}" "$current"; then
        return 0
    fi
    printf '%s\n' "$found"
}

# ////////////////////////////////////////////////////////////////////////////
# THE YAML | Functions called as name()
# ////////////////////////////////////////////////////////////////////////////

# A setting's function is named after its key, an action's after its effect. A
# list line may hold value, tab, label.

# Whole writable disks, labeled with size and model. Read-only ones, such as an
# eMMC's boot areas, take no installation.
options_disks() {
    lsblk -dn -o PATH,TYPE,RO,SIZE,MODEL | awk -v live="$(live_disk)" '
        $2 != "disk" || $3 != 0 || $1 == live || $1 ~ /^\/dev\/zram/ { next }
        { path = $1; $1 = ""; $2 = ""; $3 = ""; sub(/^ +/, ""); sub(/ +$/, ""); printf "%s\t%s  %s\n", path, path, $0 }'
}

options_keymaps() { localectl list-keymaps; }

# Networks in range in iwd's order, known and strongest first, after the scan
# ends. A name under two kinds of security shows once.
options_wifi_networks() {
    local station ordered
    if dry_run; then
        printf '%s\n' Home "Coffee Bar Free"
        return 0
    fi

    station="$(iwd_station | cut -f1)"
    # Refused while a scan runs, which serves as well.
    busctl call "$IWD" "$station" "${IWD}.Station" Scan || true
    for _ in $(seq 20); do
        sleep 0.5
        [ "$(busctl --json=short get-property "$IWD" "$station" "${IWD}.Station" Scanning | jq .data)" = false ] && break
    done

    ordered="$(busctl --json=short call "$IWD" "$station" "${IWD}.Station" GetOrderedNetworks)"
    iwd_objects | jq -r --arg iwd "$IWD" --argjson ordered "$ordered" '.data[0] as $objects
        | $ordered.data[0][] | $objects[.[0]]["\($iwd).Network"].Name.data // empty' | awk '!seen[$0]++'
}

# Loaded on answer, so the next input uses it: the Installer's or the
# Recovery's, whichever asks.
apply_keymap() {
    dry_run && return 0
    loadkeys "${ARCH_OS_VCONSOLE_KEYMAP:-$ARCH_OS_RECOVERY_KEYMAP}"
}

# The interface language's keymap.
prefill_keymap() {
    local keymap
    keymap="$(language_field 2 "$MODULE_LANGUAGE")"
    printf '%s' "${keymap:-us}"
}

# --test-passphrase only checks the keyslots.
unlocks() { printf '%s' "$1" | cryptsetup open --test-passphrase "$(target_partition)"; }

restart_machine() { systemctl reboot; }

shut_down_machine() { systemctl poweroff; }

# Not online through an interface without a wireless card. 192.0.2.1 is a
# documentation address, the route lookup sends nothing.
no_cable() {
    local route device
    check_online || return 0
    route="$(ip -o route get 192.0.2.1)" || return 0
    device="$(awk '{ for (i = 1; i < NF; i++) if ($i == "dev") print $(i + 1) }' <<<"$route")"
    [ -z "$device" ] || [ -e "/sys/class/net/${device}/phy80211" ]
}

# A LUKS header is readable without the password.
value_disk_encrypted() { [ "$(fstype "$(target_partition)")" = "crypto_LUKS" ] && echo true || echo false; }

check_disk_password() {
    dry_run && return 0
    unlocks "$ARCH_OS_RECOVERY_PASSWORD"
}

# Rollback choices, newest first: path, tab, then number, date and description
# from info.xml. No snapshot is an answer and skips the step.
options_snapshots() {
    local path list
    # Samples under --dry-run, so the page shows on any machine.
    if dry_run; then
        printf '@snapshots/2/snapshot\t2   2026-08-30 21:04:17 UTC   after a system update\n'
        printf '@snapshots/1/snapshot\t1   2026-08-29 09:12:40 UTC   first root filesystem\n'
        return 0
    fi

    # Listed first, so a btrfs that cannot list fails the rollback instead of
    # skipping it. Sorted by snapper's number, not btrfs order.
    list="$(btrfs subvolume list -o "${BTRFS_TOP}/@snapshots")" || return 1
    [ -n "$list" ] || return 0
    while read -r path; do
        printf '%s\t%s\n' "$path" "$(snapshot_label "$(printf '%s' "$path" | cut -d/ -f2)")"
    done < <(awk '{ print $NF }' <<<"$list" | sort -t/ -k2 -rn)
}

# Field by field, so a broken info.xml loses a column, not the list.
snapshot_label() {
    local info="${BTRFS_TOP}/@snapshots/${1}/info.xml"
    local date="" description=""
    if [ -r "$info" ]; then
        date="$(sed -n '0,/<date>.*<\/date>/s:.*<date>\(.*\)</date>.*:\1:p' "$info")"
        description="$(sed -n '0,/<description>.*<\/description>/s:.*<description>\(.*\)</description>.*:\1:p' "$info")"
    fi
    printf '%s' "$1"
    [ -z "$date" ] || printf '   %s UTC' "$date" # snapper records UTC
    [ -z "$description" ] || printf '   %s' "$description"
    echo
}

# On the Recovery partition, or from the ISO for a disk with one: the third
# partition, labeled recovery.
recovery_to_update() {
    if on_recovery_partition; then
        return 0
    fi
    [ -n "$ARCH_OS_RECOVERY_DISK" ] || return 1
    [ "$(lsblk -dno PARTLABEL "$(recovery_partition "$ARCH_OS_RECOVERY_DISK")" 2>/dev/null)" = recovery ]
}

# Yes if there is nothing to install. No opens the install. GitHub is asked
# first, since it may answer while the mirror check_online asks is down.
recovery_up_to_date() {
    local json found
    if ! json="$(releases_json)"; then
        check_online || exit "$EXIT_OFFLINE"
        exit "$EXIT_UNREACHABLE"
    fi
    found="$(recovery_update <<<"$json")"
    [ -z "$found" ]
}

# Ends an update however it went, with tar $1 and EFI mount point $2: nothing
# stays in memory, mounted or open for the next attempt or repair.
end_recovery_update() {
    rm -f "$1" "${1}.part" "${MNT}${RECOVERY_EFI}.new" "${2}${RECOVERY_EFI#/boot}.new"
    if mountpoint -q "$2"; then
        umount "$2"
    fi
    close_target
}

check_update_password() {
    dry_run && return 0
    unlocks "$ARCH_OS_RECOVERY_UPDATE_PASSWORD"
}

# Checksum, size and signing come before the partition is written. The boot
# image replaces the old one after read-back, so both disagree only during the
# write. The disk opens before the download, which lives in memory beside the
# up to 1 GiB that unlocking takes.
install_recovery_update() {
    local tar=/tmp/arch-os-recovery-update.tar
    # EFI partition mount point while the system stays closed.
    local esp_mnt=/run/arch-os-esp
    local json found version url digest stem part size room esp efi want have

    if ! json="$(releases_json)"; then
        check_online || exit "$EXIT_OFFLINE"
        exit "$EXIT_UNREACHABLE"
    fi
    found="$(recovery_update <<<"$json")"
    if [ -z "$found" ]; then
        echo "no Recovery to install" >&2
        exit 1
    fi
    read -r version url digest <<<"$found"

    # Leftovers of an earlier attempt go first. Arch OS signs its boot chain only
    # behind encryption, so an encrypted system is mounted for its keys.
    end_recovery_update "$tar" "$esp_mnt"
    # Not caught by the ERR trap, so the status that ended the update stays.
    # shellcheck disable=SC2064 # the paths as they are now, the locals are gone at exit
    trap "end_recovery_update ${tar@Q} ${esp_mnt@Q} || true" EXIT
    if [ "$ARCH_OS_RECOVERY_ENCRYPTED" = "true" ]; then
        printf '%s' "$ARCH_OS_RECOVERY_UPDATE_PASSWORD" | cryptsetup open "$(target_partition)" "$CRYPT"
        mount_target
        esp="${MNT}/boot"
    else
        mount_esp "$esp_mnt"
        esp="$esp_mnt"
    fi

    echo "fetching ${url##*/}"
    if ! fetch_url --progress-bar --retry 3 --retry-delay 2 "$url" -o "${tar}.part"; then
        rm -f "${tar}.part"
        check_online || exit "$EXIT_OFFLINE"
        echo "downloading ${url##*/} failed" >&2
        exit 10
    fi
    if ! echo "${digest}  ${tar}.part" | sha256sum -c - >/dev/null; then
        rm -f "${tar}.part"
        echo "${url##*/}: checksum mismatch, deleted" >&2
        exit 11
    fi
    mv -f "${tar}.part" "$tar"

    stem="arch-os-${version}-recovery"
    part="$(recovery_partition "$ARCH_OS_RECOVERY_DISK")"
    size="$(tar -tvf "$tar" "${stem}/recovery.img" | awk '{ print $3 }')"
    room="$(blockdev --getsize64 "$part")"
    if [ -z "$size" ] || [ "$size" -gt "$room" ]; then
        echo "Recovery ${version} needs ${size:-?} bytes, ${part} holds ${room}" >&2
        exit 12
    fi

    efi="${esp}${RECOVERY_EFI#/boot}"
    mkdir -p "$(dirname "$efi")"
    tar -xOf "$tar" "${stem}/recovery.efi" >"${efi}.new"

    # Signed where the system has sbctl, like its other boot files.
    if [ "$esp" != "$esp_mnt" ] && [ -x "${MNT}/usr/bin/sbctl" ]; then
        arch-chroot "$MNT" sbctl sign "${RECOVERY_EFI}.new"
    fi

    # Asked again right before the write, since a disk plugged in meanwhile may
    # carry the name.
    if ! recovery_to_update; then
        echo "${part} is no longer the Recovery to update" >&2
        exit 1
    fi
    echo "writing Recovery ${version} to ${part}"
    if ! tar -xOf "$tar" "${stem}/recovery.img" | dd of="$part" bs=4M conv=fsync status=none; then
        echo "writing ${part} failed" >&2
        exit 13
    fi

    # Flushed, so the hash reads the disk, not the page cache.
    blockdev --flushbufs "$part"
    want="$(tar -xOf "$tar" "${stem}/recovery.img" | sha256sum)"
    have="$(head -c "$size" "$part" | sha256sum)"
    if [ "$have" != "$want" ]; then
        echo "${part}: read-back differs from Recovery ${version}" >&2
        exit 13
    fi
    sync "${efi}.new"
    mv -f "${efi}.new" "$efi"
    sync
    end_recovery_update "$tar" "$esp_mnt"
    echo "Recovery ${version} installed"
}
