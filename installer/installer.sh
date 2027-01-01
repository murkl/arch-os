#!/bin/bash
# The Installer: the run in order, then the functions its tasks call.
# installer.yaml says what is asked, this script what is done, installer.conf
# holds the answers.
#
#   installer.sh              installs with the installer.conf of the start directory
#   installer.sh --plan       prints the tasks of that run as kind, task, title
#   installer.sh --task <id>  runs one of them
#
# Passwords come from ARCH_OS_PASSWORD and ARCH_OS_DISK_PASSWORD, else from the
# terminal. Sourced, it defines and exports, runs nothing:
# docs/CONTRIBUTING.md#scripts

# ////////////////////////////////////////////////////////////////////////////
# MAIN
# ////////////////////////////////////////////////////////////////////////////

main() {
    set -Eeo pipefail
    # An interrupted optional task ends the run instead of being passed.
    trap 'exit 130' INT

    load_answers
    # DRY_RUN=true from the caller installs nothing either.
    if dry_run; then set -- --plan; fi
    case "${1:-}" in
    "") install_system ;;
    --plan) DRY_RUN=true tasks ;;
    --task) run_task "$2" ;;
    *)
        echo "usage: $0 [--plan | --task <id>]" >&2
        exit 64
        ;;
    esac
}

install_system() {
    check_answers
    check_machine

    echo "Installing Arch OS on ${ARCH_OS_DISK}. All data on the disk is erased."
    ask_password ARCH_OS_PASSWORD "Password"
    if [ "$ARCH_OS_ENCRYPTION_ENABLED" = true ] && [ "$ARCH_OS_DISK_PASSWORD_ENABLED" = true ]; then
        ask_password ARCH_OS_DISK_PASSWORD "Disk password"
    fi

    # The runtime keeps the log. By hand, output and reports go to the terminal
    # and the log. The wait brings the last lines out before the prompt, bounded,
    # since a process a task left behind may hold the pipe.
    if ! reports_read; then
        exec > >(tee -ai "$MODULE_LOG") 2>&1 3>&1
        LOGGER=$!
        trap 'exec &>/dev/null 3>&-; timeout 5 tail -f -s 0.1 --pid="$LOGGER" /dev/null || true' EXIT
    fi

    FAILED=()
    tasks
    if [ "${#FAILED[@]}" -gt 0 ]; then printf 'Failed optional task: %s\n' "${FAILED[@]}"; fi
    echo "Arch OS installed"
}

# The heading of a disk warning on the new system. The runtime hands it over
# translated.
export DISK_ALERT="${DISK_ALERT:-Disk at risk}"

# In run order. A failed task ends the run, a failed optional one is passed, so a
# package Arch drops costs that task, not the installation.
tasks() {
    # ─── Live system ready, disk partitioned and mounted
    task mirrors "Rank the mirrors and refresh the keyring"
    # The one step that destroys data, after everything that can fail before it.
    task partition "Partition and format the disk"

    # ─── Base system, configured and bootable
    task pacstrap "Install the base system"
    task config "Configure the system"
    task network "Set up the hostname and network"
    # After config: the initramfs embeds every modprobe.d file and the console
    # keyboard.
    task bootloader "Install the boot loader"
    if [ "$ARCH_OS_RECOVERY_ENABLED" = true ]; then
        task recovery "Install the Recovery"
    fi
    task user "Create the user account"

    # ─── What the answers enable
    if [ "$ARCH_OS_CONTAINER_ENGINE" != none ]; then
        optional containers "Install the container engine"
    fi
    optional editor "Set up the text editor"
    if [ "$ARCH_OS_FIREWALL_ENABLED" = true ]; then
        task firewall "Set up the firewall"
    fi
    if [ "$ARCH_OS_HOUSEKEEPING_ENABLED" = true ]; then
        optional housekeeping "Set up housekeeping"
    fi
    if [ "$ARCH_OS_MULTILIB_ENABLED" = true ]; then
        task multilib "Enable 32-bit support"
    fi
    # The next two build from the AUR, after multilib, which upgrades the system
    # they build against. The AUR can be down for days, and nothing else needs
    # them. Without bootsplash, Plymouth draws its own logo.
    if [ "$ARCH_OS_AUR_HELPER_ENABLED" = true ]; then
        optional aur "Install the AUR helper"
    fi
    if [ "$ARCH_OS_BOOTSPLASH_ENABLED" = true ]; then
        optional bootsplash "Install the boot splash"
    fi
    if [ "$ARCH_OS_SHELL_ENHANCEMENT_ENABLED" = true ]; then
        optional shell "Set up the shell enhancement"
    fi
    # After the firewall, which keeps ssh closed in public until something
    # listens. A key that cannot be fetched is added later.
    if [ "$ARCH_OS_SSH_SERVER_ENABLED" = true ]; then
        optional ssh "Enable the SSH server"
    fi
    if [ "$ARCH_OS_VIRTUAL_MACHINE" = true ]; then
        optional vm-guest "Install the VM guest tools"
    fi

    # ─── Desktop and its apps, GNOME first
    if [ "$ARCH_OS_DESKTOP" != none ]; then
        task gnome "Install GNOME"
        if [ "$ARCH_OS_BACKUP" != none ]; then
            optional backup "Install the backup app"
        fi
        if [ "$ARCH_OS_BROWSER" != none ]; then
            optional browser "Install the web browser"
        fi
        # Files itself opens only Console. The extension comes from the AUR, and
        # the AUR helper keeps it updated.
        if [ "$ARCH_OS_TERMINAL" = ptyxis ] && [ "$ARCH_OS_AUR_HELPER_ENABLED" = true ]; then
            optional terminal "Add the terminal to Files"
        fi
        if [ "$ARCH_OS_DESKTOP_EXTRAS_ENABLED" = true ]; then
            optional extras "Install the desktop extras"
        fi
        if [ "$ARCH_OS_FLATPAK_ENABLED" = true ]; then
            optional flatpak "Set up Flatpak"
        fi
        task graphics "Install the graphics drivers"
    fi
    # From the AUR, after the desktop its menu entry goes into. Its first start
    # sets up a missing entry anyway.
    if [ "$ARCH_OS_MANAGER_ENABLED" = true ]; then
        optional manager "Install the System Manager"
    fi
    if [ "$ARCH_OS_DESKTOP" != none ]; then
        if [ "$ARCH_OS_RECOVERY_ENABLED" = true ]; then
            optional recovery-app "Add the Recovery to the apps"
        fi
        if [ "$ARCH_OS_DESKTOP_EXTRAS_ENABLED" = true ] && [ "$ARCH_OS_SAMBA_SHARE_ENABLED" = true ]; then
            optional samba "Set up file sharing"
        fi
    fi

    # ─── Final touches
    optional orphans "Remove orphaned packages"
    task snapper "Set up snapshots"
    # After every package change, so its check sees the final boot chain. Without
    # enrolled keys the system boots with Secure Boot off.
    if secure_boot_wanted; then
        optional secure-boot "Set up Secure Boot"
    fi
    # Last, so the log is complete.
    task copy-config "Copy the answers and the log into the system"
}

# ////////////////////////////////////////////////////////////////////////////
# THE ANSWERS
# ////////////////////////////////////////////////////////////////////////////

# The answers and what is read off the machine, exported for every task.
load_answers() {
    export MODULE_CONF="${MODULE_CONF:-${PWD}/installer.conf}"
    export MODULE_LOG="${MODULE_LOG:-${PWD}/installer.log}"
    export MODULE_LANGUAGE="${MODULE_LANGUAGE:-en}"
    if [ ! -f "$MODULE_CONF" ]; then
        echo "${MODULE_CONF} not found" >&2
        exit 1
    fi
    set -a
    # shellcheck source=/dev/null
    source "$MODULE_CONF"
    ARCH_OS_VIRTUAL_MACHINE="$(value_virtual_machine)"
    set +a
}

# Every answer the run reads, under the conditions installer.yaml asks it. Kernel
# parameters may stay empty.
check_answers() {
    local name missing=() names=(
        ARCH_OS_USERNAME ARCH_OS_HOSTNAME
        ARCH_OS_LOCALE_LANG ARCH_OS_VCONSOLE_KEYMAP ARCH_OS_VCONSOLE_FONT ARCH_OS_TIMEZONE ARCH_OS_REFLECTOR_COUNTRY
        ARCH_OS_DISK ARCH_OS_ENCRYPTION_ENABLED
        ARCH_OS_RECOVERY_ENABLED ARCH_OS_BOOTSPLASH_ENABLED
        ARCH_OS_MULTILIB_ENABLED ARCH_OS_AUR_HELPER_ENABLED ARCH_OS_CONTAINER_ENGINE ARCH_OS_FIREWALL_ENABLED
        ARCH_OS_SSH_SERVER_ENABLED ARCH_OS_HOUSEKEEPING_ENABLED ARCH_OS_EDITOR ARCH_OS_SHELL_ENHANCEMENT_ENABLED
        ARCH_OS_MANAGER_ENABLED ARCH_OS_DESKTOP
    )
    if [ "$ARCH_OS_ENCRYPTION_ENABLED" = true ]; then
        names+=(ARCH_OS_DISK_PASSWORD_ENABLED ARCH_OS_SECURE_BOOT_ENABLED)
    fi
    if [ "$ARCH_OS_SSH_SERVER_ENABLED" = true ]; then
        names+=(ARCH_OS_SSH_KEY)
    fi
    if [ "$ARCH_OS_DESKTOP" != none ]; then
        names+=(
            ARCH_OS_DESKTOP_KEYBOARD_LAYOUT ARCH_OS_DESKTOP_KEYBOARD_VARIANT
            ARCH_OS_DESKTOP_EXTRAS_ENABLED ARCH_OS_DESKTOP_SLIM_ENABLED
            ARCH_OS_BROWSER ARCH_OS_TERMINAL ARCH_OS_BACKUP ARCH_OS_FLATPAK_ENABLED
        )
        if [ "$ARCH_OS_FLATPAK_ENABLED" = true ]; then names+=(ARCH_OS_BAZAAR_ENABLED); fi
        if [ "$ARCH_OS_DESKTOP_EXTRAS_ENABLED" = true ]; then names+=(ARCH_OS_SAMBA_SHARE_ENABLED); fi
    fi

    for name in "${names[@]}"; do
        [ -n "${!name:-}" ] || missing+=("$name")
    done
    if [ "${#missing[@]}" -gt 0 ]; then
        echo "${MODULE_CONF} lacks ${missing[*]}" >&2
        exit 1
    fi
    # The new system keeps a copy of the file.
    if grep -qE 'ARCH_OS_(DISK_)?PASSWORD=' "$MODULE_CONF"; then
        echo "${MODULE_CONF} holds a password. Remove it and enter it when asked." >&2
        exit 1
    fi
}

# Password $1 from the environment, else typed twice under title $2.
ask_password() {
    local first="" second
    [ -z "${!1:-}" ] || return 0
    if [ ! -t 0 ]; then
        echo "${1} not set and no terminal to enter it" >&2
        exit 1
    fi
    while [ -z "$first" ]; do
        IFS= read -rsp "${2}: " first
        echo
        IFS= read -rsp "Repeat: " second
        echo
        if [ "$first" != "$second" ]; then
            echo "The two entries do not match."
            first=""
        fi
    done
    export "${1}=${first}"
}

# ////////////////////////////////////////////////////////////////////////////
# CHECKS
# ////////////////////////////////////////////////////////////////////////////

# What the machine must offer. The first no ends the run. Internet last, after
# the keyboard a Wi-Fi password is typed on.
check_machine() {
    require on_arch_live_image "Arch Linux live system required. Boot from the Arch OS ISO."
    require is_root "Root privileges required. Log in as root and start again."
    require booted_in_uefi "UEFI required. Switch the firmware to UEFI mode and start again."
    require secure_boot_off "Secure Boot enabled. Disable it in the firmware settings and start again."
    require check_online "No internet connection. Plug in a cable to continue."
}

# Ends with message $2 where function $1 says no.
require() {
    "$1" && return 0
    echo "$2" >&2
    exit 1
}

# ////////////////////////////////////////////////////////////////////////////
# TASK
# ////////////////////////////////////////////////////////////////////////////

task() { step task "$@"; }
optional() { step optional "$@"; }

# Task $2 with title $3 in a process of its own, so nothing it sets reaches the
# next one. No stdin: a task never asks.
step() {
    local kind="$1" id="$2" title="$3" status=0
    if dry_run; then
        printf '%s\t%s\t%s\n' "$kind" "$id" "$title"
        return 0
    fi
    report start "$id" "$title"
    bash "${BASH_SOURCE[0]}" --task "$id" </dev/null || status=$?
    report end "$id" "$status"
    [ "$status" -ne 0 ] || return 0
    [ "$kind" = optional ] || exit "$status"
    FAILED+=("$title")
}

# One event of the run on fd 3, its fields split by tabs:
#   start  task  title
#   fail   task  status  file  line  command
#   end    task  status
# A task that chose its status with exit ends without a fail.
report() {
    local IFS=$'\t'
    printf '%s\n' "$*" >&3
}

# Whether the runtime reads the events.
reports_read() { { : >&3; } 2>/dev/null; }

run_task() {
    TASK="$1"
    TASK_FILE="$(dirname "${BASH_SOURCE[0]}")/tasks/${1}.sh"
    TASK_LINE=0 TASK_COMMAND=""
    reports_read || exec 3>&2
    # The DEBUG trap keeps the task's last own line, for a last line that fails
    # without a failed command, such as `[ a = b ] && echo never`. Under -e a
    # syntax error would end the shell before the ERR trap.
    set +e -T
    trap 'task_failed $? "$LINENO" "$BASH_COMMAND"' ERR
    trap '[ "${BASH_SOURCE[0]}" != "$TASK_FILE" ] || { TASK_LINE=$LINENO TASK_COMMAND=$BASH_COMMAND; }' DEBUG
    # shellcheck source=/dev/null
    source "$TASK_FILE"
}

# ////////////////////////////////////////////////////////////////////////////
# TRAP
# ////////////////////////////////////////////////////////////////////////////

# Reports a command that failed with status $1 at line $2 as $3, and ends the
# task. Within a helper, the task's line that called it counts. Inside $(…) or
# ( … ) only the subshell ends, and the enclosing command decides.
task_failed() {
    [ "$BASH_SUBSHELL" -eq 0 ] || exit "$1"
    local frame line="$2" command="$3"
    for ((frame = 1; frame < ${#BASH_SOURCE[@]}; frame++)); do
        [ "${BASH_SOURCE[frame]}" != "$TASK_FILE" ] || break
        line="${BASH_LINENO[frame]}"
    done
    if [ "$frame" -eq "${#BASH_SOURCE[@]}" ]; then
        line="$TASK_LINE" command="$TASK_COMMAND"
    fi
    report fail "$TASK" "$1" "$TASK_FILE" "$line" "${command//[$'\n\t']/ }"
    exit "$1"
}

# ////////////////////////////////////////////////////////////////////////////
# THE BASICS
# ////////////////////////////////////////////////////////////////////////////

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

# Exit codes described under errors: in installer.yaml. Task and action codes start at 10.
export EXIT_OFFLINE=3
export EXIT_AUR=5 # online, AUR unreachable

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

# The smallest disk in GiB per profile, as docs/README.md names it. The Installer
# refuses a smaller one.
export CORE_GIB=16
export DESKTOP_GIB=32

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

# The value byte of UEFI global variable $1, such as SecureBoot. Nothing where
# the firmware lacks it.
efi_global() {
    local var="${EFIVARS}/${1}-8be4df61-93ca-11d2-aa0d-00e098032b8c"
    [ ! -r "$var" ] || od -An -t u1 -j 4 -N 1 "$var" | tr -d ' '
}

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

# Column $1 of data/countries for territory code $2, empty for none.
country_field() {
    awk -F'\t' -v col="$1" -v code="$2" 'code != "" && $1 == code { print $col }' "$(installer_data)/countries"
}

# Layouts, variants and model localectl converts console keymap $1 to, as
# "layouts variants model" with - for none: the first row of systemd's table
# that xkb has, as localed verifies it, its model where xkb lists it. Empty for
# a keymap the table lacks.
converted_keymap() {
    awk -v keymap="$1" '
        FNR == 1 { file++ }
        file == 1 && /^! / { section = $2; next }
        file == 1 && section == "model" && NF { models[$1] }
        file == 1 && section == "layout" && NF { layouts[$1] }
        file == 1 && section == "variant" && NF { variants[$2 $1] }
        file == 2 && !/^#/ && $1 == keymap {
            n = split($2, layout, ",")
            split($4 == "-" ? "" : $4, variant, ",")
            known = 1
            for (i = 1; i <= n; i++)
                known = known && (layout[i] in layouts) && (variant[i] == "" || (layout[i] ":" variant[i]) in variants)
            if (known) { print $2, $4, ($3 in models ? $3 : "-"); exit }
        }
    ' /usr/share/X11/xkb/rules/base.lst /usr/share/systemd/kbd-model-map
}

# What auto resolves to, also shown in each list's auto row.

# The console keyboard as localectl converts it, else as data/languages names
# it, else xkb's us. A language on its own console keymap keeps its layouts,
# since the console lacks some scripts: ar has us there and ara,us on the desktop.
auto_layout() {
    local layout keymap="$ARCH_OS_VCONSOLE_KEYMAP"
    if [ "$keymap" = "$(language_field 2 "$ARCH_OS_LOCALE_LANG")" ]; then
        layout="$(language_field 3 "$ARCH_OS_LOCALE_LANG")"
    else
        layout="$(converted_keymap "$keymap")"
        layout="${layout%% *}"
        [ -n "$layout" ] || layout="$(awk -v keymap="$keymap" '!/^#/ && $2 == keymap { print $3; exit }' "$(installer_data)/languages")"
    fi
    printf '%s' "${layout:-us}"
}

# The variant converted with the console keyboard, while the desktop keeps the
# layouts it came with.
auto_variant() {
    local layout variant
    read -r layout variant _ <<<"$(converted_keymap "$ARCH_OS_VCONSOLE_KEYMAP")"
    if [ -n "$layout" ] && [ "$layout" = "$(desktop_layout)" ] && [ "$variant" != - ]; then
        printf '%s' "$variant"
    else
        printf none
    fi
}

# none, not empty: the console keeps its font, and reflector ranks every mirror.
auto_font() {
    local font
    font="$(language_field 4 "$ARCH_OS_LOCALE_LANG")"
    printf '%s' "${font:-none}"
}

# none is an answer and means unset.
not_none() { [ "$1" = "none" ] || printf '%s' "$1"; }

# Answer $1 as applied, auto resolved by function $2.
resolved() {
    local value="$1"
    if [ -z "$value" ] || [ "$value" = "auto" ]; then
        value="$("$2")"
    fi
    not_none "$value"
}

desktop_layout() { resolved "$ARCH_OS_DESKTOP_KEYBOARD_LAYOUT" auto_layout; }
# The territory code of a country data/countries names, which reflector matches
# like a name and which survives a renaming, as Turkey to Türkiye. A name the
# table lacks goes as typed.
mirror_country() {
    local country code
    country="$(not_none "$ARCH_OS_REFLECTOR_COUNTRY")"
    [ -n "$country" ] || return 0
    code="$(awk -F'\t' -v name="$country" '!/^#/ && $2 == name { print $1 }' "$(installer_data)/countries")"
    printf '%s' "${code:-$country}"
}

# ////////////////////////////////////////////////////////////////////////////
# HARDWARE AND BOOT CHAIN
# ////////////////////////////////////////////////////////////////////////////

microcode() {
    if grep -q GenuineIntel /proc/cpuinfo; then
        echo intel-ucode
    elif grep -q AuthenticAMD /proc/cpuinfo; then
        echo amd-ucode
    fi
}

# Each GPU as vendor, tab, PCI device ID. A virtual machine's adapter matches
# none of the three.
graphics_cards() {
    local dev vendor
    for dev in /sys/bus/pci/devices/*; do
        [[ $(<"${dev}/class") == 0x03* ]] || continue
        case "$(<"${dev}/vendor")" in
        0x8086) vendor=intel ;;
        0x1002) vendor=amd ;;
        0x10de) vendor=nvidia ;;
        *) continue ;;
        esac
        printf '%s\t%s\n' "$vendor" "$(<"${dev}/device")"
    done
}

# Arch OS signs its boot chain only behind encryption.
secure_boot_wanted() {
    [ "$ARCH_OS_SECURE_BOOT_ENABLED" = "true" ] && [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ]
}

# The Recovery image the ISO carries beside the Installer:
# docs/REFERENCE.md#recovery-partition
export RECOVERY_IMAGE=/opt/arch-os-recovery

# On the EFI partition, where systemd-boot lists it on its own.
export RECOVERY_EFI=/boot/EFI/Linux/arch-os-recovery.efi

# Recovery partition size: twice the image, so an update can grow.
export RECOVERY_MIB=1024

# ////////////////////////////////////////////////////////////////////////////
# INTO THE NEW SYSTEM
# ////////////////////////////////////////////////////////////////////////////

# Retried, since the network fails. pacman's own timeout moves a dead mirror's
# download to the next.
export RETRIES=5
export RETRY_WAIT=10

# Runs the command up to $1 times, named $2 in the output, and returns its last
# status. A timeout's 124 ends it, since a hung command hangs again. The callee
# reads the attempt's number from `attempt`.
retried() {
    local tries="$1" label="$2" attempt status=0
    shift 2
    for ((attempt = 1; attempt <= tries; attempt++)); do
        [ "$attempt" -gt 1 ] && echo "retry ${attempt}/${tries}: ${label}"
        status=0
        "$@" || status=$?
        if [ "$status" -eq 0 ] || [ "$status" -eq 124 ]; then break; fi
        if [ "$attempt" -lt "$tries" ]; then sleep "$RETRY_WAIT"; fi
    done
    return "$status"
}

# A repeat refreshes the databases first: a package the mirrors replaced since
# the last sync fails the same way every time. With -u, since Arch supports no
# partial upgrade. Not beside a caller's own -yu: given twice, pacman downgrades.
pacman_attempt() {
    local operation=-S
    [ "$attempt" -gt 1 ] && [[ " $* " != *" -yu "* ]] && operation=-Syu
    arch-chroot "$MNT" pacman "$operation" --noconfirm --needed "$@"
}

chroot_pacman_install() {
    retried "$RETRIES" "pacman -S $*" pacman_attempt "$@" && return 0
    echo "pacman failed after ${RETRIES} attempts: $*" >&2
    check_online || exit "$EXIT_OFFLINE"
    return 1
}

# Drop-in $1 from stdin, readable by root only, as sudo demands. Removed if
# visudo rejects it: one invalid file there breaks all of sudo.
# https://wiki.archlinux.org/title/Sudo
sudoers_rule() {
    local file="${MNT}/etc/sudoers.d/${1}"
    mkdir -p "${MNT}/etc/sudoers.d"
    cat >"$file"
    chmod 0440 "$file"
    arch-chroot "$MNT" visudo -cqf "/etc/sudoers.d/${1}" && return 0
    rm -f "$file"
    echo "sudo rule ${1} rejected and removed" >&2
    return 1
}

# File $1 from stdin. pacman has no drop-in directory, so each gets its own
# Include: a glob matching nothing stops pacman. https://man.archlinux.org/man/pacman.conf.5
pacman_include() {
    local file="/etc/pacman.d/${1}"
    cat >"${MNT}${file}"
    grep -qxF "Include = ${file}" "${MNT}/etc/pacman.conf" ||
        echo "Include = ${file}" >>"${MNT}/etc/pacman.conf"
}

# Attempts, and seconds per attempt: a build that hits the limit has hung.
AUR_RETRIES=3
AUR_TIMEOUT=2700

# Built as the user, with passwordless sudo for pacman only and for the build
# only. One compile job per GiB of RAM, since more run a live system out of
# memory.
chroot_aur_install() {
    local repo="$1"
    local url="https://aur.archlinux.org/${repo}.git"
    local dir jobs cores build status=0

    chroot_pacman_install git base-devel || return

    jobs=$(($(awk '/^MemTotal:/ { print $2 }' /proc/meminfo) / 1048576))
    cores="$(nproc)"
    [ "$jobs" -lt 1 ] && jobs=1
    [ "$jobs" -gt "$cores" ] && jobs="$cores"

    dir="$(mktemp -u "/home/${ARCH_OS_USERNAME}/.aur-${repo}.XXXX")"
    # The clone as fetch_url fetches: https only, and a stall ends it.
    build="rm -rf ${dir} && GIT_ALLOW_PROTOCOL=https git -c http.lowSpeedLimit=1024 -c http.lowSpeedTime=60"
    build="${build} clone --depth 1 ${url} ${dir} && cd ${dir}"
    # make takes its jobs from a makepkg.conf read last, since makepkg.conf
    # overrides MAKEFLAGS from the environment. cargo reads its variable, and its
    # caches stay in the build directory, not 100 MB in the new home.
    build="${build} && mkdir -p ${dir}/.config/pacman"
    build="${build} && echo 'MAKEFLAGS=\"-j${jobs}\"' >${dir}/.config/pacman/makepkg.conf"
    build="${build} && XDG_CONFIG_HOME=${dir}/.config CARGO_BUILD_JOBS=${jobs}"
    build="${build} CARGO_HOME=${dir}/.cargo XDG_CACHE_HOME=${dir}/.cache"
    build="${build} makepkg -s --noconfirm --needed"
    # Not makepkg -i, which installs every package of a split one, and these can
    # conflict.
    build="${build} && sudo pacman -U --noconfirm --needed ./${repo}-[0-9]*.pkg.tar.zst"

    # The build needs root only for pacman. The rule expires after the longest
    # possible run, so an aborted run leaves no passwordless sudo.
    local until
    until="$(date -u -d "+$((AUR_RETRIES * (AUR_TIMEOUT + RETRY_WAIT))) seconds" +%Y%m%d%H%M%SZ)"
    echo "%wheel ALL=(ALL:ALL) NOTAFTER=${until} NOPASSWD: /usr/bin/pacman" | sudoers_rule 99-aur-build || return

    echo "building ${repo} from the AUR with ${jobs} job(s)"
    retried "$AUR_RETRIES" "building ${repo} from the AUR" as_user timeout "$AUR_TIMEOUT" bash -c "$build" || status=$?
    if [ "$status" -eq 124 ]; then
        echo "building ${repo} from the AUR stopped after $((AUR_TIMEOUT / 60)) minutes" >&2
    fi

    # Revoked before anything can fail, or passwordless sudo stays.
    rm -f "${MNT}/etc/sudoers.d/99-aur-build"
    rm -rf "${MNT}${dir}" || echo "build directory ${dir} not removed" >&2

    [ "$status" -eq 0 ] && return 0
    echo "building ${repo} from the AUR failed" >&2
    check_online || exit "$EXIT_OFFLINE"
    fetch_url -sI --max-time 20 https://aur.archlinux.org >/dev/null || exit "$EXIT_AUR"
    return "$status"
}

# Runs the command as the user, since makepkg refuses root. env -i hides
# passwords from every build script and drops root's runtime directory, which
# the user cannot write.
as_user() {
    arch-chroot "$MNT" /usr/bin/runuser -u "$ARCH_OS_USERNAME" -- env -i \
        HOME="/home/${ARCH_OS_USERNAME}" USER="$ARCH_OS_USERNAME" LOGNAME="$ARCH_OS_USERNAME" \
        PATH="$PATH" LANG=C.UTF-8 "$@"
}

# Desktop entry of the chosen browser. Two differ from their package name.
browser_entry() {
    case "$ARCH_OS_BROWSER" in
    epiphany) echo org.gnome.Epiphany.desktop ;;
    vivaldi) echo vivaldi-stable.desktop ;;
    *) echo "${ARCH_OS_BROWSER}.desktop" ;;
    esac
}

# Skips service $1 offline instead of failing it.
skip_offline() {
    mkdir -p "${MNT}/etc/systemd/system/${1}.d"
    cat >"${MNT}/etc/systemd/system/${1}.d/online.conf" <<'EOF'
# Written by Arch OS. Skipped instead of failed while archlinux.org is unreachable.
[Service]
ExecCondition=/usr/bin/curl -sfI --proto =https --connect-timeout 10 --max-time 20 -o /dev/null https://archlinux.org
EOF
}

# The user's home in the new system, seen from the live system.
user_home() { printf '%s/home/%s' "$MNT" "$ARCH_OS_USERNAME"; }

# Hands the home back to the user: what root wrote is root's.
own_home() {
    arch-chroot "$MNT" chown -R "${ARCH_OS_USERNAME}:${ARCH_OS_USERNAME}" "/home/${ARCH_OS_USERNAME}"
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

# UTF-8 locales glibc supports, without @ variants. SUPPORTED, not locale.gen,
# which hand edits change.
options_locales() {
    sed -n 's/^\([a-z]\{2,3\}\(_[A-Z]\{2\}\)\{0,1\}\)\(\.UTF-8\)\{0,1\} UTF-8$/\1/p' /usr/share/i18n/SUPPORTED | sort -u
}

# The interface language's own country locale: de gives de_DE. Else en_US,
# which is generated anyway, not Afar from the first row.
prefill_locale() {
    local lang="$MODULE_LANGUAGE"
    if [[ $lang =~ ^[a-z]{2,3}$ ]] && grep -q "^${lang}_${lang^^}\(\.UTF-8\)\{0,1\} UTF-8$" /usr/share/i18n/SUPPORTED; then
        printf '%s_%s' "$lang" "${lang^^}"
        return 0
    fi
    printf 'en_US'
}

# kbd's fonts, which every installation has, not the console font folder, which
# also holds the ISO's own fonts.
options_fonts() {
    printf 'auto\tauto (%s)\n' "$(auto_font)"
    echo none
    pacman -Qlq kbd | sed -n 's|^/usr/share/kbd/consolefonts/\([^/]*\)\.psfu\{0,1\}\(\.gz\)\{0,1\}$|\1|p' | sort -u
}

options_timezones() { timedatectl list-timezones; }

# The chosen country's zone, UTC rather than Africa/Abidjan for none.
prefill_timezone() {
    local locale="${ARCH_OS_LOCALE_LANG%%.*}" territory="" zone
    [[ $locale == *_* ]] && territory="${locale#*_}"
    zone="$(country_field 3 "$territory")"
    printf '%s' "${zone:-UTC}"
}

# Applied to the live system at once, so the log uses the target's zone. Only
# /etc/localtime changes, the hardware clock stays.
apply_timezone() {
    dry_run && return 0
    timedatectl set-timezone "$ARCH_OS_TIMEZONE"
}

options_countries() {
    echo none
    # "-" marks a country without an Arch mirror.
    awk -F'\t' '!/^#/ && $2 != "-" { print $2 }' "$(installer_data)/countries"
}

value_virtual_machine() { if systemd-detect-virt -q; then echo true; else echo false; fi; }

options_layouts() {
    printf 'auto\tauto (%s)\n' "$(auto_layout)"
    localectl list-x11-keymap-layouts
}

options_variants() {
    local layout
    layout="$(desktop_layout)"
    [ -n "$layout" ] || return 0

    printf 'auto\tauto (%s)\n' "$(auto_variant)"
    echo none
    # localectl exits 1 for a layout without variants. The layout comes from the
    # same file, so it exists. A variant applies to the first of several.
    localectl list-x11-keymap-variants "${layout%%,*}" 2>/dev/null || allow 1
}

booted_in_uefi() { [ -d /sys/firmware/efi ]; }

# The firmware's own flag, which no tool can reword.
secure_boot_off() { [ "$(efi_global SecureBoot)" != 1 ]; }

# ////////////////////////////////////////////////////////////////////////////
# START
# ////////////////////////////////////////////////////////////////////////////

# Run, not sourced.
if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
