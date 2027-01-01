#!/bin/bash
# The Recovery: the run in order, then the functions its tasks call.
# recovery.yaml says what is asked, this script what is done, recovery.conf holds
# the disk.
#
#   recovery.sh              repairs with the recovery.conf of the start directory
#   recovery.sh --plan       prints the tasks of that run as kind, task, title
#   recovery.sh --task <id>  runs one of them
#
# The snapshot, or none, comes from ARCH_OS_RECOVERY_SNAPSHOT and whether the
# boot files are rebuilt from ARCH_OS_RECOVERY_BOOT. The password comes from
# ARCH_OS_RECOVERY_PASSWORD, else from the terminal. Sourced, it defines and
# exports, runs nothing: docs/CONTRIBUTING.md#scripts

# shellcheck source=../runtime/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/../runtime/lib.sh"

# ////////////////////////////////////////////////////////////////////////////
# THE RUN
# ////////////////////////////////////////////////////////////////////////////

export DONE="Arch OS repaired"

# In run order. The system stays mounted, for the shell offered afterwards.
tasks() {
    task system "Unlock and mount the system"
    if [ "$ARCH_OS_RECOVERY_SNAPSHOT" != none ]; then
        task snapshot "Roll back to a snapshot"
    fi
    if [ "$ARCH_OS_RECOVERY_BOOT" = true ]; then
        task boot "Rebuild the boot files"
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# BEFORE THE RUN
# ////////////////////////////////////////////////////////////////////////////

check_answers() { need_answers ARCH_OS_RECOVERY_DISK ARCH_OS_RECOVERY_SNAPSHOT ARCH_OS_RECOVERY_BOOT; }

# No network: a repair downloads nothing, and the network may be what broke.
check_machine() {
    require on_arch_live_image "Arch Linux live system required. Boot from the Arch OS ISO."
    require is_root "Root privileges required. Log in as root and start again."
}

ask_passwords() {
    echo "Repairing the system on ${ARCH_OS_RECOVERY_DISK}."
    if disk_encrypted; then ask_password ARCH_OS_RECOVERY_PASSWORD "Encryption password"; fi
}

# ////////////////////////////////////////////////////////////////////////////
# THE ERRORS
# ////////////////////////////////////////////////////////////////////////////

# Exit codes described under errors: in recovery.yaml, beside EXIT_OFFLINE.
export EXIT_UNREACHABLE=4 # online, GitHub unreachable
export EXIT_NO_SYSTEM=6   # no Arch OS on the disk
export EXIT_LAYOUT=7      # its subvolumes are not the Installer's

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
    { lsblk -dnro FSTYPE,LABEL "$part" 2>/dev/null || true; } | awk -F'[ ]' -v part="$part" '
        $1 == "crypto_LUKS" || ($1 == "btrfs" && $2 == "BTRFS") { print part }'
}

# A LUKS header is readable without the password.
disk_encrypted() { [ "$(fstype "$(target_partition)")" = crypto_LUKS ]; }

target_device() {
    if disk_encrypted; then
        printf '/dev/mapper/%s' "$CRYPT"
    else
        target_partition
    fi
}

# Without -d, an unlocked LUKS partition reports the btrfs inside.
fstype() { lsblk -dno FSTYPE "$1" 2>/dev/null || true; }

# Unlocks the disk and mounts the top level of its btrfs, where a rollback works
# and the snapshots lie. Starts from a closed disk, whatever an earlier attempt
# left half open.
open_target() {
    local part device
    close_target || return
    part="$(target_partition)"
    if [ -z "$part" ]; then
        echo "${ARCH_OS_RECOVERY_DISK} holds no Arch OS installation: partition 2 is neither LUKS nor btrfs labeled BTRFS." >&2
        exit "$EXIT_NO_SYSTEM"
    fi

    # On stdin, never on a command line visible in /proc.
    if disk_encrypted && ! printf '%s' "$ARCH_OS_RECOVERY_PASSWORD" | cryptsetup open "$part" "$CRYPT"; then
        echo "The password did not unlock ${part}." >&2
        return 1
    fi

    device="$(target_device)"
    if [ "$(fstype "$device")" != btrfs ]; then
        echo "No btrfs on ${device}, so no Arch OS installation." >&2
        exit "$EXIT_NO_SYSTEM"
    fi
    mount --mkdir -t btrfs -o "${BTRFS_OPTS},subvolid=5" "$device" "$BTRFS_TOP"
}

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

# Unmounted first, since a mounted system cannot be locked.
close_target() {
    swapoff -a || true
    sync
    unmount_target || return
    if mountpoint -q "$BTRFS_TOP"; then
        umount -R "$BTRFS_TOP" || return
    fi
    if [ -e "/dev/mapper/${CRYPT}" ]; then
        cryptsetup close "$CRYPT"
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# THE RECOVERY UPDATE
# ////////////////////////////////////////////////////////////////////////////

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

# --test-passphrase only checks the keyslots.
unlocks() { printf '%s' "$1" | cryptsetup open --test-passphrase "$(target_partition)"; }

check_disk_password() {
    dry_run && return 0
    unlocks "$ARCH_OS_RECOVERY_PASSWORD"
}

# Rollback choices, none first, then newest first: path, tab, then number, date
# and description from info.xml. They lie on the disk, which is closed again.
options_snapshots() {
    local path list
    echo none
    # Samples under --dry-run, so the page shows on any machine.
    if dry_run; then
        printf '@snapshots/2/snapshot\t2   2026-08-30 21:04:17 UTC   after a system update\n'
        printf '@snapshots/1/snapshot\t1   2026-08-29 09:12:40 UTC   first root filesystem\n'
        return 0
    fi

    trap 'close_target >&2' EXIT
    open_target >&2 || return
    if [ ! -d "${BTRFS_TOP}/@snapshots" ]; then
        echo "${ARCH_OS_RECOVERY_DISK} lacks @snapshots, which the Installer of this release creates." >&2
        exit "$EXIT_LAYOUT"
    fi
    # Listed first, so a btrfs that cannot list fails the question instead of
    # offering no snapshot. Sorted by snapper's number, not btrfs order.
    list="$(btrfs subvolume list -o "${BTRFS_TOP}/@snapshots")" || return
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

# A snapshot may hold other kernel modules than /boot.
prefill_boot() { if [ "$ARCH_OS_RECOVERY_SNAPSHOT" = none ]; then echo false; else echo true; fi; }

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
    if disk_encrypted; then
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

# ////////////////////////////////////////////////////////////////////////////
# START
# ////////////////////////////////////////////////////////////////////////////

# Run, not sourced.
if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
