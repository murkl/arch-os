#!/usr/bin/env bash

##############################################################################
# ARCH OS RECOVERY | Repairs the system on the disk of recovery.conf
##############################################################################

# recovery.sh              repairs with recovery.conf of the start directory
# recovery.sh --plan       prints the tasks of that run as kind, task, title
# recovery.sh --task <id>  runs one of them
#
# recovery.yaml holds the questions, this script the work. Three answers come
# from the environment only: ARCH_OS_RECOVERY_SNAPSHOT (a number or none),
# ARCH_OS_RECOVERY_BOOT (true or false) and ARCH_OS_RECOVERY_PASSWORD, which the
# terminal asks for otherwise. Sourced, it only defines and exports
# (docs/CONTRIBUTING.md#scripts).

# shellcheck source=../runtime/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/../runtime/lib.sh"

# SCRIPT
export DONE="Arch OS repaired"

# DISK
export CRYPT="recovery"                  # Mapper name of the unlocked disk
export BTRFS_TOP="/run/arch-os-recovery" # Top level, outside MNT no chroot sees it

# RELEASE
REPO="murkl/arch-os"

# ERRORS (texts under errors: in recovery.yaml)
export EXIT_UNREACHABLE=4 # Online, but GitHub unreachable
export EXIT_NO_SYSTEM=6   # No Arch OS on the disk
export EXIT_LAYOUT=7      # Its subvolumes are not the Installer's

# ////////////////////////////////////////////////////////////////////////////
# EXECUTORS
# ////////////////////////////////////////////////////////////////////////////

# The system stays mounted for the shell offered afterwards
exec_tasks() {
    task system "Unlock and mount the system"
    if [ "$ARCH_OS_RECOVERY_SNAPSHOT" != "none" ]; then
        task snapshot "Roll back to a snapshot"
    fi
    if [ "$ARCH_OS_RECOVERY_BOOT" = "true" ]; then
        task boot "Rebuild the boot files"
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# VALIDATORS
# ////////////////////////////////////////////////////////////////////////////

validate_properties() {
    properties_require ARCH_OS_RECOVERY_DISK ARCH_OS_RECOVERY_SNAPSHOT ARCH_OS_RECOVERY_BOOT
}

# ----------------------------------------------------------------------------

# No network, a repair downloads nothing and the network may be what broke
validate_machine() {
    validate_require on_arch_live_image \
        "Arch Linux live system required. Boot from the Arch OS ISO."
    validate_require is_root \
        "Root privileges required. Log in as root and start again."
}

# ----------------------------------------------------------------------------

validate_disk_password() {
    dry_run && return 0
    unlocks "$ARCH_OS_RECOVERY_PASSWORD"
}

# ----------------------------------------------------------------------------

validate_update_password() {
    dry_run && return 0
    unlocks "$ARCH_OS_RECOVERY_UPDATE_PASSWORD"
}

# ----------------------------------------------------------------------------

# Check password $1 against the keyslots only
unlocks() { printf '%s' "$1" | cryptsetup open --test-passphrase "$(target_partition)"; }

# ////////////////////////////////////////////////////////////////////////////
# SELECTORS
# ////////////////////////////////////////////////////////////////////////////

select_passwords() {
    echo "Repairing the system on ${ARCH_OS_RECOVERY_DISK}."
    if disk_encrypted; then
        select_password ARCH_OS_RECOVERY_PASSWORD "Encryption password"
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# TARGET SYSTEM
# ////////////////////////////////////////////////////////////////////////////

# The system partition if it is LUKS or btrfs labeled BTRFS (-r keeps an empty
# column)
target_partition() {
    local part
    part="$(system_partition "$ARCH_OS_RECOVERY_DISK")"
    { lsblk -dnro FSTYPE,LABEL "$part" 2>/dev/null || true; } | awk -F'[ ]' -v part="$part" '
        $1 == "crypto_LUKS" || ($1 == "btrfs" && $2 == "BTRFS") { print part }
    '
}

# ----------------------------------------------------------------------------

# A LUKS header is readable without the password
disk_encrypted() { [ "$(fstype "$(target_partition)")" = "crypto_LUKS" ]; }

# ----------------------------------------------------------------------------

target_device() {
    if disk_encrypted; then
        printf '/dev/mapper/%s' "$CRYPT"
    else
        target_partition
    fi
}

# ----------------------------------------------------------------------------

# File system of device $1 (without -d LUKS reports the btrfs inside)
fstype() { lsblk -dno FSTYPE "$1" 2>/dev/null || true; }

# ----------------------------------------------------------------------------

# Unlock the disk and mount the top level of its btrfs with the snapshots
open_target() {
    local part device

    # Close what an earlier attempt left half open
    close_target || return

    # Get partition
    part="$(target_partition)"
    if [ -z "$part" ]; then
        log_fail "${ARCH_OS_RECOVERY_DISK} holds no Arch OS installation:" \
            "partition 2 is neither LUKS nor btrfs labeled BTRFS."
        exit "$EXIT_NO_SYSTEM"
    fi

    # Unlock (password on stdin, /proc shows a command line)
    if disk_encrypted &&
        ! printf '%s' "$ARCH_OS_RECOVERY_PASSWORD" | cryptsetup open "$part" "$CRYPT"; then
        log_fail "The password did not unlock ${part}."
        return 1
    fi

    # Mount
    device="$(target_device)"
    if [ "$(fstype "$device")" != "btrfs" ]; then
        log_fail "No btrfs on ${device}, so no Arch OS installation."
        exit "$EXIT_NO_SYSTEM"
    fi
    mount --mkdir -t btrfs -o "${BTRFS_OPTS},subvolid=5" "$device" "$BTRFS_TOP"
}

# ----------------------------------------------------------------------------

# Mount the layout of the Installer, @ first (fstab may be broken)
mount_target() {
    local device subvolume path
    device="$(target_device)"
    while IFS=$'\t' read -r subvolume path; do
        mount --mkdir -t btrfs -o "${BTRFS_OPTS},subvol=${subvolume}" "$device" "${MNT}${path%/}"
    done < <(btrfs_subvolumes)
    mount_esp "${MNT}/boot"
}

# ----------------------------------------------------------------------------

# Check the EFI partition and mount it at $1, a start broken during a write
# leaves FAT inconsistent
mount_esp() {
    local esp
    esp="$(boot_partition "$ARCH_OS_RECOVERY_DISK")"

    # Unmount what an interrupted run left, fsck.fat would write past the kernel
    if findmnt -no TARGET -S "$esp" >&2; then
        log_warn "unmounting the EFI partition ${esp} left mounted there"
        umount -A "$esp"
    fi

    # Check (exits 1 for errors it fixed)
    fsck.fat -a "$esp" || allow 1

    # Mount (-w, or mount falls back to read-only if it is mounted so elsewhere)
    mount --mkdir -w -t vfat "$esp" "$1"
}

# ----------------------------------------------------------------------------

# Move each subvolume inside $1 to the same place in $2, such as the image of a
# machine or container: no snapshot holds them
carry_subvolumes() {
    local target="${BTRFS_TOP}/$2"
    local paths path place

    # List subvolumes
    paths="$(btrfs subvolume list -o "${BTRFS_TOP}/$1" |
        sed 's/^ID [0-9]* gen [0-9]* top level [0-9]* path //')"
    [ -n "$paths" ] || return 0

    # Check every place first, a refusal changes nothing (never through a link,
    # which resolves on the live system)
    while read -r path; do
        place="${target}/${path#*/}"
        if [ "$(realpath -m "$place")" != "$place" ]; then
            log_fail "/${path#*/} is a subvolume, and ${2} has a link there"
            return 1
        fi
        if [ -e "$place" ] && [ -z "$(find "$place" -maxdepth 0 -type d -empty)" ]; then
            log_fail "/${path#*/} is a subvolume, and ${2} holds something else there"
            return 1
        fi
    done <<<"$paths"

    # Move subvolumes
    while read -r path; do
        place="${target}/${path#*/}"
        [ ! -e "$place" ] || rmdir "$place"
        mkdir -p "$(dirname "$place")"
        mv -T "${BTRFS_TOP}/${path}" "$place"
        log_info "moved the subvolume /${path#*/} to ${2}"
    done <<<"$paths"
}

# ----------------------------------------------------------------------------

# Unmount first, a mounted system cannot be locked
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
# RELEASE
# ////////////////////////////////////////////////////////////////////////////

releases_json() {
    fetch_url -sS --max-time 20 "https://api.github.com/repos/${REPO}/releases?per_page=100"
}

# ----------------------------------------------------------------------------

# URL and sha256 of each asset ending in $1, from releases JSON on stdin (old
# assets have no sha256)
asset_in() {
    jq -r --arg suffix "$1" '.[] | .assets[]?
        | select(.browser_download_url | endswith($suffix))
        | "\(.browser_download_url) \(.digest // "" | ltrimstr("sha256:"))"'
}

# ----------------------------------------------------------------------------

# Whether version $1 is newer than $2 (semver: 2.1.0-dev before 2.1.0)
newer() {
    local release1="${1%%-*}"
    local release2="${2%%-*}"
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
# RECOVERY UPDATE
# ////////////////////////////////////////////////////////////////////////////

# Whether this is the Recovery of the disk it repairs (archisodevice names the
# UUID of its partition)
on_recovery_partition() {
    local uuid
    uuid="$(sed -n 's/.*archisodevice=UUID=\([^ ]*\).*/\1/p' /proc/cmdline)"
    [ -n "$uuid" ] && [ -n "$ARCH_OS_RECOVERY_DISK" ] &&
        [ "$(blkid -p -s UUID -o value \
            "$(recovery_partition "$ARCH_OS_RECOVERY_DISK")" 2>/dev/null)" = "$uuid" ]
}

# ----------------------------------------------------------------------------

# Version of the Recovery systemd-boot lists for the partition, nothing if an
# aborted update left the two apart
recovery_version() {
    local listed=""
    local status=0
    local uuid esp mnt

    uuid="$(blkid -p -s UUID -o value "$(recovery_partition "$ARCH_OS_RECOVERY_DISK")")" || return 0
    esp="$(boot_partition "$ARCH_OS_RECOVERY_DISK")"

    # List boot entries of the EFI partition, mounted briefly if it is not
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

    # Print version
    jq -r --arg device "archisodevice=UUID=${uuid}( |\")" \
        'first(.[] | select(tostring | test($device)) | .version // empty) // empty' <<<"$listed"
}

# ----------------------------------------------------------------------------

# Newest stable Recovery as version, URL and sha256, from releases JSON on
# stdin. Same major version only, another may expect another disk layout.
newest_recovery() {
    local newest=""
    local major url digest version

    major="$(printf '%s' "$MODULE_VERSION" | cut -d. -f1)"
    while read -r url digest; do
        version="${url##*/arch-os-}"
        version="${version%-recovery-x86_64.tar}"
        [[ $version =~ ^${major}\.[0-9]+\.[0-9]+$ ]] && [ -n "$digest" ] || continue
        if [ -z "$newest" ] || newer "$version" "${newest%% *}"; then
            newest="${version} ${url} ${digest}"
        fi
    done < <(asset_in -recovery-x86_64.tar)

    [ -z "$newest" ] || echo "$newest"
}

# ----------------------------------------------------------------------------

# What an update installs, as newest_recovery prints it: a newer one than the
# disk has, or the newest if the one of the disk does not boot
recovery_update() {
    local found current

    found="$(newest_recovery)"
    [ -n "$found" ] || return 0

    # Get current version
    if on_recovery_partition; then
        current="$MODULE_VERSION"
    else
        current="$(recovery_version)"
    fi

    # Up to date
    if [ -n "$current" ] && ! newer "${found%% *}" "$current"; then
        return 0
    fi
    echo "$found"
}

# ----------------------------------------------------------------------------

# End an update however it went, with tar $1 and EFI mount point $2: nothing
# stays in memory, mounted or open
end_recovery_update() {
    rm -f "$1" "${1}.part" "${MNT}${RECOVERY_EFI}.new" "${2}${RECOVERY_EFI#/boot}.new"
    if mountpoint -q "$2"; then
        umount "$2"
    fi
    close_target
}

# ////////////////////////////////////////////////////////////////////////////
# YAML | Functions called as name()
# ////////////////////////////////////////////////////////////////////////////

# Snapshots, none first, then newest first
options_snapshots() {
    local number list
    echo none

    # Print samples only
    if dry_run; then
        printf '2\t2   2026-08-30 21:04:17 UTC   after a system update\n'
        printf '1\t1   2026-08-29 09:12:40 UTC   first root filesystem\n'
        return 0
    fi

    # Open disk & close it again
    trap 'close_target >&2' EXIT
    open_target >&2 || return
    if [ ! -d "${BTRFS_TOP}/@snapshots" ]; then
        log_fail "${ARCH_OS_RECOVERY_DISK} lacks @snapshots," \
            "which the Installer of this release creates."
        exit "$EXIT_LAYOUT"
    fi

    # List snapshots (a failure must not look like no snapshot)
    list="$(btrfs subvolume list -o "${BTRFS_TOP}/@snapshots")" || return
    [ -n "$list" ] || return 0

    # Sort by number of snapper
    while read -r number; do
        printf '%s\t%s\n' "$number" "$(snapshot_label "$number")"
    done < <(awk '{ print $NF }' <<<"$list" | cut -d/ -f2 | sort -rn)
}

# ----------------------------------------------------------------------------

# Number, date and description of snapshot $1 (read field by field, a broken
# info.xml loses a column, not the list)
snapshot_label() {
    local info="${BTRFS_TOP}/@snapshots/${1}/info.xml"
    local date=""
    local description=""

    if [ -r "$info" ]; then
        date="$(sed -n '0,/<date>.*<\/date>/s:.*<date>\(.*\)</date>.*:\1:p' "$info")"
        description="$(sed -n '0,/<description>.*<\/description>/{
            s:.*<description>\(.*\)</description>.*:\1:p
        }' "$info")"
    fi

    printf '%s' "$1"
    [ -z "$date" ] || printf '   %s UTC' "$date" # snapper records UTC
    [ -z "$description" ] || printf '   %s' "$description"
    echo
}

# ----------------------------------------------------------------------------

# Rebuild after a rollback, the snapshot may hold other modules than /boot
prefill_boot() {
    if [ "$ARCH_OS_RECOVERY_SNAPSHOT" = "none" ]; then
        echo false
    else
        echo true
    fi
}

# ----------------------------------------------------------------------------

# Whether there is a Recovery to update: this one or the third partition of the
# disk, labeled recovery
recovery_to_update() {
    if on_recovery_partition; then
        return 0
    fi
    [ -n "$ARCH_OS_RECOVERY_DISK" ] || return 1
    [ "$(lsblk -dno PARTLABEL \
        "$(recovery_partition "$ARCH_OS_RECOVERY_DISK")" 2>/dev/null)" = "recovery" ]
}

# ----------------------------------------------------------------------------

# Whether there is nothing to install, no opens the install. GitHub is asked
# first, it may answer while the mirror of check_online is down.
recovery_up_to_date() {
    local json found
    if ! json="$(releases_json)"; then
        check_online || exit "$EXIT_OFFLINE"
        exit "$EXIT_UNREACHABLE"
    fi
    found="$(recovery_update <<<"$json")"
    [ -z "$found" ]
}

# ----------------------------------------------------------------------------

# Everything that can refuse the update comes before the partition is written.
# The boot image follows last, so both differ only during the write.
install_recovery_update() {
    local tar="/tmp/arch-os-recovery-update.tar"
    local esp_mnt="/run/arch-os-esp" # Mount point if the system stays closed
    local json found version url digest stem part size room esp efi want have

    # Find update
    if ! json="$(releases_json)"; then
        check_online || exit "$EXIT_OFFLINE"
        exit "$EXIT_UNREACHABLE"
    fi
    found="$(recovery_update <<<"$json")"
    if [ -z "$found" ]; then
        log_fail "no Recovery to install"
        exit 1
    fi
    read -r version url digest <<<"$found"

    # Remove leftovers of an earlier attempt, now and at exit (true keeps the
    # status that ended the update)
    end_recovery_update "$tar" "$esp_mnt"
    # shellcheck disable=SC2064 # Expanded now, the locals are gone at exit
    trap "end_recovery_update ${tar@Q} ${esp_mnt@Q} || true" EXIT

    # Mount the encrypted system for its signing keys, otherwise only the EFI
    # partition. Before the download, unlocking takes up to 1 GiB of memory too.
    if disk_encrypted; then
        printf '%s' "$ARCH_OS_RECOVERY_UPDATE_PASSWORD" |
            cryptsetup open "$(target_partition)" "$CRYPT"
        mount_target
        esp="${MNT}/boot"
    else
        mount_esp "$esp_mnt"
        esp="$esp_mnt"
    fi

    # ------------------------------------------------------------------------

    # Download
    log_info "fetching ${url##*/}"
    if ! fetch_url --progress-bar --retry 3 --retry-delay 2 "$url" -o "${tar}.part"; then
        rm -f "${tar}.part"
        check_online || exit "$EXIT_OFFLINE"
        log_fail "downloading ${url##*/} failed"
        exit 10
    fi

    # Check checksum
    if ! echo "${digest}  ${tar}.part" | sha256sum -c - >/dev/null; then
        rm -f "${tar}.part"
        log_fail "${url##*/}: checksum mismatch, deleted"
        exit 11
    fi
    mv -f "${tar}.part" "$tar"

    # Check size
    stem="arch-os-${version}-recovery"
    part="$(recovery_partition "$ARCH_OS_RECOVERY_DISK")"
    size="$(tar -tvf "$tar" "${stem}/recovery.img" | awk '{ print $3 }')"
    room="$(blockdev --getsize64 "$part")"
    if [ -z "$size" ] || [ "$size" -gt "$room" ]; then
        log_fail "Recovery ${version} needs ${size:-?} bytes, ${part} holds ${room}"
        exit 12
    fi

    # ------------------------------------------------------------------------

    # Extract boot image
    efi="${esp}${RECOVERY_EFI#/boot}"
    mkdir -p "$(dirname "$efi")"
    tar -xOf "$tar" "${stem}/recovery.efi" >"${efi}.new"

    # Sign it if the system has sbctl
    if [ "$esp" != "$esp_mnt" ] && [ -x "${MNT}/usr/bin/sbctl" ]; then
        arch-chroot "$MNT" sbctl sign "${RECOVERY_EFI}.new"
    fi

    # Check partition again, a disk plugged in meanwhile may carry the name
    if ! recovery_to_update; then
        log_fail "${part} is no longer the Recovery to update"
        exit 1
    fi

    # Write partition
    log_info "writing Recovery ${version} to ${part}"
    if ! tar -xOf "$tar" "${stem}/recovery.img" |
        dd of="$part" bs=4M conv=fsync status=none; then
        log_fail "writing ${part} failed"
        exit 13
    fi

    # Check written partition (flushed, the hash reads the disk, not the cache)
    blockdev --flushbufs "$part"
    want="$(tar -xOf "$tar" "${stem}/recovery.img" | sha256sum)"
    have="$(head -c "$size" "$part" | sha256sum)"
    if [ "$have" != "$want" ]; then
        log_fail "${part}: read-back differs from Recovery ${version}"
        exit 13
    fi

    # Replace boot image
    sync "${efi}.new"
    mv -f "${efi}.new" "$efi"
    sync

    # Cleanup
    end_recovery_update "$tar" "$esp_mnt"
    log_info "Recovery ${version} installed"
}

# ////////////////////////////////////////////////////////////////////////////
# START
# ////////////////////////////////////////////////////////////////////////////

# Run, not sourced.
if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
