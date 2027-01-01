# What the Installer and the Recovery share: the run, and the functions of both.
# installer.sh and recovery.sh source this file first. Each defines:
#
#   check_answers   calls need_answers with what its run reads
#   check_machine   calls require with what the machine must offer
#   ask_passwords   calls ask_password where the run needs one
#   tasks           calls task and optional in run order
#   DONE            the last line of a finished run
#
# Its tasks/ folder and its answers in <module>.conf go by the script's name.

# The script that sourced this one.
MODULE_SCRIPT="${BASH_SOURCE[1]:-}"

# ////////////////////////////////////////////////////////////////////////////
# MAIN
# ////////////////////////////////////////////////////////////////////////////

# Without an argument the whole run, on the answers of the start directory:
# docs/CONTRIBUTING.md#by-hand
main() {
    set -Eeo pipefail
    # An interrupted optional task ends the run instead of being passed.
    trap 'exit 130' INT

    load_answers
    # DRY_RUN=true from the caller changes nothing either.
    if dry_run; then set -- --plan; fi
    case "${1:-}" in
    "") run_module ;;
    --plan) DRY_RUN=true tasks ;;
    --task) run_task "$2" ;;
    *)
        echo "usage: $0 [--plan | --task <id>]" >&2
        exit 64
        ;;
    esac
}

# What can refuse the run comes before its first task.
run_module() {
    check_answers
    check_machine
    ask_passwords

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
    echo "$DONE"
}

# ////////////////////////////////////////////////////////////////////////////
# THE ANSWERS
# ////////////////////////////////////////////////////////////////////////////

# Exported for every task.
load_answers() {
    local name
    name="$(basename "$MODULE_SCRIPT" .sh)"
    export MODULE_CONF="${MODULE_CONF:-${PWD}/${name}.conf}"
    export MODULE_LOG="${MODULE_LOG:-${PWD}/${name}.log}"
    export MODULE_LANGUAGE="${MODULE_LANGUAGE:-en}"
    if [ ! -f "$MODULE_CONF" ]; then
        echo "${MODULE_CONF} not found" >&2
        exit 1
    fi
    set -a
    # shellcheck source=/dev/null
    source "$MODULE_CONF"
    set +a
}

# Ends the run where an answer named here is missing, or a password is stored.
need_answers() {
    local name missing=()
    for name; do
        [ -n "${!name:-}" ] || missing+=("$name")
    done
    if [ "${#missing[@]}" -gt 0 ]; then
        echo "${MODULE_CONF} lacks ${missing[*]}" >&2
        exit 1
    fi
    if grep -q 'PASSWORD=' "$MODULE_CONF"; then
        echo "${MODULE_CONF} holds a password. Remove it and enter it when asked." >&2
        exit 1
    fi
}

# Password $1 from the environment, else typed under title $2, twice where $3 is
# new.
ask_password() {
    local entry="" again
    [ -z "${!1:-}" ] || return 0
    if [ ! -t 0 ]; then
        echo "${1} not set and no terminal to enter it" >&2
        exit 1
    fi
    while [ -z "$entry" ]; do
        IFS= read -rsp "${2}: " entry
        echo
        [ "${3:-}" = new ] || continue
        IFS= read -rsp "Repeat: " again
        echo
        if [ "$entry" != "$again" ]; then
            echo "The two entries do not match."
            entry=""
        fi
    done
    export "${1}=${entry}"
}

# ////////////////////////////////////////////////////////////////////////////
# CHECKS
# ////////////////////////////////////////////////////////////////////////////

# Ends with message $2, and status $3 where it has one, where function $1 says no.
require() {
    "$1" && return 0
    echo "$2" >&2
    exit "${3:-1}"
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
    bash "$MODULE_SCRIPT" --task "$id" </dev/null || status=$?
    report end "$id" "$status"
    [ "$status" -ne 0 ] || return 0
    [ "$kind" = optional ] || exit "$status"
    FAILED+=("$title")
}

# One event on fd 3, its fields split by tabs:
#   start  task  title
#   fail   task  status  file  line  command  function
#   end    task  status
# A task that chose its status with exit ends without a fail. Only an action
# names a function.
report() {
    local IFS=$'\t'
    printf '%s\n' "$*" >&3
}

# Whether the runtime reads the events.
reports_read() { { : >&3; } 2>/dev/null; }

run_task() {
    TASK="$1"
    TASK_FILE="$(dirname "$MODULE_SCRIPT")/tasks/${1}.sh"
    set_traps
    # shellcheck source=/dev/null
    source "$TASK_FILE"
}

# Function $1 as a task, for the runtime's actions. Its file is the one that
# defines it, this one or the module's.
run_action() {
    TASK="$1"
    read -r _ _ TASK_FILE <<<"$(shopt -s extdebug && declare -F "$1")"
    set_traps
    "$1"
}

# ////////////////////////////////////////////////////////////////////////////
# TRAP
# ////////////////////////////////////////////////////////////////////////////

# Under -e a syntax error would end the shell before the ERR trap. The DEBUG trap
# keeps the task's last own line, for a last line that fails without a failed
# command, such as `[ a = b ] && echo never`.
set_traps() {
    set +e -ETo pipefail
    TASK_LINE=0 TASK_COMMAND="" TASK_FUNCTION=""
    reports_read || exec 3>&2
    trap 'task_failed $? "$LINENO" "$BASH_COMMAND"' ERR
    trap 'keep_line "$LINENO" "$BASH_COMMAND"' DEBUG
}

keep_line() {
    [ "${BASH_SOURCE[1]}" = "$TASK_FILE" ] || return 0
    case "${FUNCNAME[1]}" in run_action | task_failed | report) return 0 ;; esac
    TASK_LINE="$1" TASK_COMMAND="$2" TASK_FUNCTION="${FUNCNAME[1]}"
}

# Reports a command that failed with status $1 at line $2 as $3, and ends the
# task. Within a helper, the task's line that called it counts. Inside $(…) or
# ( … ) only the subshell ends, and the enclosing command decides.
task_failed() {
    [ "$BASH_SUBSHELL" -eq 0 ] || exit "$1"
    local frame line="$2" command="$3" function=""
    for ((frame = 1; frame < ${#BASH_SOURCE[@]}; frame++)); do
        [ "${BASH_SOURCE[frame]}" != "$TASK_FILE" ] || break
        line="${BASH_LINENO[frame]}"
    done
    function="${FUNCNAME[frame]:-}"
    if [ "$frame" -eq "${#BASH_SOURCE[@]}" ] || [ "$function" = run_action ]; then
        line="$TASK_LINE" command="$TASK_COMMAND" function="$TASK_FUNCTION"
    fi
    # A task's file is named after it, an action's is not.
    [ "${TASK_FILE##*/}" != "${TASK}.sh" ] || function=""
    report fail "$TASK" "$1" "$TASK_FILE" "$line" "${command//[$'\n\t']/ }" "$function"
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

# What tasks copy into the new system, and the tables lists are read from.
installer_data() { printf '%s/../installer/data' "$(dirname "${BASH_SOURCE[0]}")"; }

# ////////////////////////////////////////////////////////////////////////////
# THE ERRORS
# ////////////////////////////////////////////////////////////////////////////

# Exit codes described under errors: in both yaml files. Each script names its
# own from 4 on. Task and action codes start at 10.
export EXIT_OFFLINE=3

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
    replace "${root}/usr/local/lib/arch-os/boot-tries.sh" <"$(installer_data)/system/boot-tries.sh"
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

# On the EFI partition, where systemd-boot lists it on its own.
export RECOVERY_EFI=/boot/EFI/Linux/arch-os-recovery.efi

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
