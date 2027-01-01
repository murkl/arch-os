##############################################################################
# ARCH OS LIBRARY | The run and the functions of Installer and Recovery
##############################################################################

# Sourced first by installer.sh and recovery.sh. Each defines:
#
#   validate_properties   calls properties_require with what its run reads
#   validate_machine      calls validate_require with what the machine needs
#   select_passwords      calls select_password where the run needs one
#   exec_tasks            calls task and optional in run order
#   DONE                  the last line of a finished run
#
# The tasks/ folder and the answers in <module>.conf go by the script's name.

# SCRIPT
MODULE_SCRIPT="${BASH_SOURCE[1]:-}" # The script that sourced this one

# SYSTEM
export MNT="/mnt"         # Root of the system to install or repair
export KERNEL="linux-zen" # The only kernel Arch OS installs

# FILESYSTEM (docs/REFERENCE.md)
export BTRFS_OPTS="noatime,compress=zstd:1"

# BOOT (docs/REFERENCE.md#fallback)
# UKI_DIR is not EFI/Linux, where systemd-boot would list the images twice. The
# Recovery lies there to be listed.
export BOOT_TRIES=3 # Starts per entry before the next one
export UKI_DIR="/boot/EFI/arch-os"
export RECOVERY_EFI="/boot/EFI/Linux/arch-os-recovery.efi"
export EFIVARS="/sys/firmware/efi/efivars" # Values follow four attribute bytes

# NETWORK
IWD="net.connman.iwd" # Read over D-Bus, iwctl prints tables for people

# ERRORS (texts under errors: in both yaml files). The scripts add their own from
# 4 on, tasks and actions from 10.
export EXIT_OFFLINE=3

# ////////////////////////////////////////////////////////////////////////////
# MAIN
# ////////////////////////////////////////////////////////////////////////////

# Without an argument the whole run (docs/CONTRIBUTING.md#by-hand)
main() {
    set -Eeo pipefail

    # An interrupted optional task ends the run instead of being passed
    trap 'exit 130' INT

    # Load answers
    properties_source

    # DRY_RUN=true from the caller changes nothing either
    if dry_run; then set -- --plan; fi

    case "${1:-}" in
    "") exec_module ;;
    --plan) DRY_RUN=true exec_tasks ;;
    --task) process_task "$2" ;;
    *)
        log_fail "usage: $0 [--plan | --task <id>]"
        exit 64
        ;;
    esac
}

# ----------------------------------------------------------------------------

exec_module() {

    # Everything that can refuse the run comes before its first task
    validate_properties
    validate_machine
    select_passwords

    # Write output to terminal and logfile (the runtime keeps its own log)
    if ! process_reported; then
        exec > >(tee -ai "$MODULE_LOG") 2>&1 3>&1
        LOGGER=$!
        trap 'trap_exit' EXIT
    fi

    # Run tasks
    FAILED=()
    exec_tasks

    # Print result
    if [ "${#FAILED[@]}" -gt 0 ]; then
        printf 'Failed optional task: %s\n' "${FAILED[@]}"
    fi
    log_info "$DONE"
}

# ----------------------------------------------------------------------------

task() { exec_step task "$@"; }
optional() { exec_step optional "$@"; }

# ----------------------------------------------------------------------------

# Run task $2 with title $3 in its own process (no stdin, a task never asks)
exec_step() {
    local kind="$1"
    local id="$2"
    local title="$3"
    local status=0

    # Print only
    if dry_run; then
        printf '%s\t%s\t%s\n' "$kind" "$id" "$title"
        return 0
    fi

    # Run task
    process_report start "$id" "$title"
    bash "$MODULE_SCRIPT" --task "$id" </dev/null || status=$?
    process_report end "$id" "$status"

    # Only a failed optional task is passed
    [ "$status" -ne 0 ] || return 0
    [ "$kind" = "optional" ] || exit "$status"
    FAILED+=("$title")
}

# ////////////////////////////////////////////////////////////////////////////
# PROPERTIES
# ////////////////////////////////////////////////////////////////////////////

# Load and export the answers for every task
properties_source() {
    local name
    name="$(basename "$MODULE_SCRIPT" .sh)"

    export MODULE_CONF="${MODULE_CONF:-${PWD}/${name}.conf}"
    export MODULE_LOG="${MODULE_LOG:-${PWD}/${name}.log}"
    export MODULE_LANGUAGE="${MODULE_LANGUAGE:-en}"

    if [ ! -f "$MODULE_CONF" ]; then
        log_fail "${MODULE_CONF} not found"
        exit 1
    fi

    set -a # Auto export variables
    # shellcheck source=/dev/null
    source "$MODULE_CONF"
    set +a
}

# ----------------------------------------------------------------------------

# End the run if one of the named answers is missing or a password is stored
properties_require() {
    local name
    local missing=()

    # Check answers
    for name; do
        [ -n "${!name:-}" ] || missing+=("$name")
    done
    if [ "${#missing[@]}" -gt 0 ]; then
        log_fail "${MODULE_CONF} lacks ${missing[*]}"
        exit 1
    fi

    # Check passwords
    if grep -q 'PASSWORD=' "$MODULE_CONF"; then
        log_fail "${MODULE_CONF} holds a password. Remove it and enter it when asked."
        exit 1
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# VALIDATORS
# ////////////////////////////////////////////////////////////////////////////

# End with message $2 and status $3 (default: 1) if function $1 says no
validate_require() {
    "$1" && return 0
    log_fail "$2"
    exit "${3:-1}"
}

# ////////////////////////////////////////////////////////////////////////////
# SELECTORS
# ////////////////////////////////////////////////////////////////////////////

# Password $1 from the environment or typed under title $2 (twice if $3 is new)
select_password() {
    local password=""
    local password_check

    # Already set
    [ -z "${!1:-}" ] || return 0

    if [ ! -t 0 ]; then
        log_fail "${1} not set and no terminal to enter it"
        exit 1
    fi

    while [ -z "$password" ]; do
        IFS= read -rsp "${2}: " password
        echo
        [ "${3:-}" = "new" ] || continue

        # Check again
        IFS= read -rsp "Repeat: " password_check
        echo
        if [ "$password" != "$password_check" ]; then
            echo "The two entries do not match."
            password=""
        fi
    done

    export "${1}=${password}"
}

# ////////////////////////////////////////////////////////////////////////////
# PROCESS
# ////////////////////////////////////////////////////////////////////////////

# Run tasks/$1.sh
process_task() {
    TASK="$1"
    TASK_FILE="$(dirname "$MODULE_SCRIPT")/tasks/${1}.sh"
    trap_init
    # shellcheck source=/dev/null
    source "$TASK_FILE"
}

# ----------------------------------------------------------------------------

# Run function $1 as a task for the actions of the runtime
process_action() {
    TASK="$1"
    read -r _ _ TASK_FILE <<<"$(shopt -s extdebug && declare -F "$1")" # The file defining it
    trap_init
    "$1"
}

# ----------------------------------------------------------------------------

# Write one event to fd 3, its fields split by tabs:
#
#   start  task  title
#   fail   task  status  file  line  command  function
#   end    task  status
#
# A status chosen with exit ends without a fail, only an action names a function
process_report() {
    local IFS=$'\t'
    printf '%s\n' "$*" >&3
}

# ----------------------------------------------------------------------------

# Whether the runtime reads the events
process_reported() { { : >&3; } 2>/dev/null; }

# ----------------------------------------------------------------------------

# Accept the named exit codes of the previous command: grep x file || allow 1
allow() {
    local status=$?
    local code
    for code; do
        if [ "$status" -eq "$code" ]; then return 0; fi
    done
    return "$status"
}

# ////////////////////////////////////////////////////////////////////////////
# TRAP FUNCTIONS
# ////////////////////////////////////////////////////////////////////////////

# No -e, a syntax error would end the shell before the ERR trap
trap_init() {
    set +e -ETo pipefail
    TASK_LINE=0
    TASK_COMMAND=""
    TASK_FUNCTION=""
    process_reported || exec 3>&2
    trap 'trap_error $? "$LINENO" "$BASH_COMMAND"' ERR
    trap 'trap_debug "$LINENO" "$BASH_COMMAND"' DEBUG
}

# ----------------------------------------------------------------------------

# Keep the task's last own line, for a last line that fails without a failed
# command: [ a = b ] && echo never
trap_debug() {
    [ "${BASH_SOURCE[1]}" = "$TASK_FILE" ] || return 0
    case "${FUNCNAME[1]}" in
    process_action | process_report | trap_error | log_info | log_warn | log_fail) return 0 ;;
    esac
    TASK_LINE="$1"
    TASK_COMMAND="$2"
    TASK_FUNCTION="${FUNCNAME[1]}"
}

# ----------------------------------------------------------------------------

# Report the command $3 that failed with status $1 at line $2 and end the task
trap_error() {

    # In $(...) or (...) only the subshell ends, the enclosing command decides
    [ "$BASH_SUBSHELL" -eq 0 ] || exit "$1"

    local frame
    local line="$2"
    local command="$3"
    local function=""

    # In a helper the line of the task that called it counts
    for ((frame = 1; frame < ${#BASH_SOURCE[@]}; frame++)); do
        [ "${BASH_SOURCE[frame]}" != "$TASK_FILE" ] || break
        line="${BASH_LINENO[frame]}"
    done
    function="${FUNCNAME[frame]:-}"

    # No line of the task failed, take its last one
    if [ "$frame" -eq "${#BASH_SOURCE[@]}" ] || [ "$function" = "process_action" ]; then
        line="$TASK_LINE"
        command="$TASK_COMMAND"
        function="$TASK_FUNCTION"
    fi

    # The file of a task is named after it, the file of an action is not
    [ "${TASK_FILE##*/}" != "${TASK}.sh" ] || function=""

    process_report fail "$TASK" "$1" "$TASK_FILE" "$line" "${command//[$'\n\t']/ }" "$function"
    exit "$1"
}

# ----------------------------------------------------------------------------

# Wait for the last lines of the log (bounded, a left process may hold the pipe)
trap_exit() {
    exec &>/dev/null 3>&-
    timeout 5 tail -f -s 0.1 --pid="$LOGGER" /dev/null || true
}

# ////////////////////////////////////////////////////////////////////////////
# LOGGING
# ////////////////////////////////////////////////////////////////////////////

# Level by stream, the runtime shows stderr under a failed task
log_info() { echo "$*"; }
log_warn() { echo "$*" >&2; }
log_fail() { echo "$*" >&2; }

# ////////////////////////////////////////////////////////////////////////////
# HELPER
# ////////////////////////////////////////////////////////////////////////////

dry_run() { [ "$DRY_RUN" = "true" ]; }

is_root() { [ "$(id -u)" -eq 0 ]; }

# Files copied into the new system and the tables behind the lists
installer_data() { printf '%s/../installer/data' "$(dirname "${BASH_SOURCE[0]}")"; }

# ////////////////////////////////////////////////////////////////////////////
# NETWORK
# ////////////////////////////////////////////////////////////////////////////

# The only way out for a request. Ends below 1 KiB/s for a minute, a stalled
# connection would stay open forever.
fetch_url() {
    curl -Lf --proto '=https' --proto-redir '=https' --tlsv1.2 --connect-timeout 10 \
        --speed-limit 1024 --speed-time 60 "$@"
}

# ----------------------------------------------------------------------------

# HTTPS, a captive portal answers ping too. A mirror run by Arch, archlinux.org
# can be down while the mirrors serve.
check_online() {
    dry_run && return 0
    fetch_url -sI --connect-timeout 5 --max-time 10 https://geo.mirror.pkgbuild.com >/dev/null
}

# ----------------------------------------------------------------------------

has_wifi_card() { compgen -G '/sys/class/ieee80211/*' >/dev/null; }

# ----------------------------------------------------------------------------

# Whether no cable is online (192.0.2.1 is a documentation address, the route
# lookup sends nothing)
no_cable() {
    local route device
    check_online || return 0
    route="$(ip -o route get 192.0.2.1)" || return 0
    device="$(awk '{ for (i = 1; i < NF; i++) if ($i == "dev") print $(i + 1) }' <<<"$route")"
    [ -z "$device" ] || [ -e "/sys/class/net/${device}/phy80211" ]
}

# ----------------------------------------------------------------------------

# Every object of iwd by path, each interface with its properties
# https://git.kernel.org/pub/scm/network/wireless/iwd.git/tree/doc
iwd_objects() {
    busctl --json=short call "$IWD" / org.freedesktop.DBus.ObjectManager GetManagedObjects
}

# ----------------------------------------------------------------------------

# The Wi-Fi station as path and name split by a tab, or nothing
iwd_station() {
    local station=""
    has_wifi_card || return 0

    # Start iwd
    if on_live_image && ! systemctl is-active -q iwd; then
        systemctl start iwd
    fi

    # A fresh iwd lists the card only after a moment
    for _ in $(seq 10); do
        station="$(iwd_objects | jq -r --arg iwd "$IWD" 'first(.data[0] | to_entries[]
            | select(.value | has("\($iwd).Station"))
            | "\(.key)\t\(.value["\($iwd).Device"].Name.data)")')"
        [ -n "$station" ] && break
        sleep 0.5
    done
    printf '%s' "$station"
}

# ----------------------------------------------------------------------------

# Name of the station for iwctl
wifi_station() { iwd_station | cut -f2; }

# ----------------------------------------------------------------------------

# Wait for DHCP, which completes a few seconds after joining
wifi_online() {
    for _ in $(seq 6); do
        check_online && return 0
        sleep 2
    done
    return 1
}

# ----------------------------------------------------------------------------

# Without --dont-ask iwctl prompts for a passphrase on the runtime's terminal
join_wifi() {
    iwctl --dont-ask station "$(wifi_station)" connect "$ARCH_OS_WIFI_SSID"
    wifi_online || true
}

# ----------------------------------------------------------------------------

# The only secret on a command line, iwctl takes it no other way without an
# agent. A wrong passphrase shows as no address.
join_wifi_with_passphrase() {
    iwctl --passphrase "$ARCH_OS_WIFI_PASSPHRASE" \
        station "$(wifi_station)" connect "$ARCH_OS_WIFI_SSID" || exit 10
    wifi_online || exit 10
}

# ////////////////////////////////////////////////////////////////////////////
# LIVE IMAGE
# ////////////////////////////////////////////////////////////////////////////

# The archiso mount or the kernel parameter, either suffices
on_live_image() { [ -d /run/archiso ] || grep -qs archisobasedir /proc/cmdline; }

# The archiso image of another distribution is not Arch
on_arch_live_image() { on_live_image && grep -qs '^ID=arch$' /etc/os-release; }

# ----------------------------------------------------------------------------

# The disk the live system runs from, no module writes to it (Ventoy maps the
# image from a partition)
live_disk() {
    local device
    lsblk -nro PATH,MOUNTPOINT | awk '$2 ~ /^\/run\/archiso/ { print $1 }' |
        while read -r device; do
            lsblk -nrso PATH,TYPE "$device"
        done | awk '!found && $2 == "disk" { print $1; found = 1 }'
}

# ////////////////////////////////////////////////////////////////////////////
# PARTITIONS
# ////////////////////////////////////////////////////////////////////////////

# Partition $2 of disk $1 (a name ending in a digit takes a p: nvme0n1p1)
part_of() {
    local separator=""
    [[ "$1" =~ [0-9]$ ]] && separator="p"
    printf '%s%s%s' "$1" "$separator" "$2"
}

boot_partition() { part_of "$1" 1; }
system_partition() { part_of "$1" 2; }
recovery_partition() { part_of "$1" 3; }

# ----------------------------------------------------------------------------

# Subvolumes and their mount points (docs/REFERENCE.md)
btrfs_subvolumes() {
    printf '%s\t%s\n' \
        @ / \
        @home /home \
        @snapshots /.snapshots \
        @log /var/log \
        @cache /var/cache \
        @tmp /var/tmp
}

# ----------------------------------------------------------------------------

# Unmount the target. -R, as -A would unmount the rollback's snapshots too.
# fuser -M, as a target that is no mount point resolves to the live system.
unmount_target() {
    mountpoint -q "$MNT" || return 0
    umount -R "$MNT" && return 0

    # Log and kill what still holds it
    log_info "target busy, held by:"
    fuser -Mvm "$MNT" || true
    fuser -Mkm "$MNT" || true
    sleep 2 # The kernel releases the files with a delay

    umount -R "$MNT"
}

# ////////////////////////////////////////////////////////////////////////////
# BOOT ENTRIES | Written by the Installer, restored by the Recovery
# ////////////////////////////////////////////////////////////////////////////

# Boot images of kind $1 (uki or image), main before fallback
images_of() {
    if [ "$1" = "uki" ]; then
        echo "${UKI_DIR}/arch-${KERNEL}.efi"
        echo "${UKI_DIR}/arch-${KERNEL}-fallback.efi"
    else
        echo "/boot/initramfs-${KERNEL}.img"
        echo "/boot/initramfs-${KERNEL}-fallback.img"
    fi
}

# ----------------------------------------------------------------------------

# Write file $1 from stdin beside it, flush and rename. The next boot reads the
# old or the new file, never half (FAT has no journal).
replace() {
    cat >"${1}.new"
    sync "${1}.new"
    mv -f "${1}.new" "$1"
}

# ----------------------------------------------------------------------------

# Create mkinitcpio preset in the system at $1 for kind $2
boot_preset() {
    local preset="$1/etc/mkinitcpio.d/${KERNEL}.preset"
    local images
    mapfile -t images < <(images_of "$2")

    if [ "$2" = "uki" ]; then
        {
            echo "# Written by Arch OS. The kernel on the encrypted root, since every rebuilt UKI"
            echo "# is signed: on the EFI partition anyone could swap it."
            echo "ALL_kver=\"/var/lib/arch-os/vmlinuz-${KERNEL}\""
            echo "ALL_cmdline=\"/etc/kernel/cmdline\""
            echo "PRESETS=('default' 'fallback')"
            echo "default_uki=\"${images[0]}\""
            echo "fallback_uki=\"${images[1]}\""
            echo "fallback_options=\"-S autodetect\""
        } | replace "$preset"
    else
        {
            echo "# Written by Arch OS."
            echo "ALL_kver=\"/boot/vmlinuz-${KERNEL}\""
            echo "PRESETS=('default' 'fallback')"
            echo "default_image=\"${images[0]}\""
            echo "fallback_image=\"${images[1]}\""
            echo "fallback_options=\"-S autodetect\""
        } | replace "$preset"
    fi
}

# ----------------------------------------------------------------------------

# The image mkinitcpio builds kernel $2 of the system at $1 from (ALL_kver of
# its preset, default: /boot)
kernel_image() {
    local preset="$1/etc/mkinitcpio.d/$2.preset"
    local kver=""
    [ ! -f "$preset" ] || kver="$(sed -n 's|^ALL_kver="\(/[^"]*\)"$|\1|p' "$preset")"
    printf '%s' "${kver:-/boot/vmlinuz-$2}"
}

# ----------------------------------------------------------------------------

# Create boot entries, loader.conf and the boot-tries service in the system at
# $1 for kind $2, with command line $3 for kind image
boot_entries() {
    local root="$1"
    local kind="$2"
    local cmdline="$3"
    local entries="${root}/boot/loader/entries"
    local script="${root}/usr/local/lib/arch-os/boot-tries.sh"
    local names=(main main-fallback)
    local titles=("Arch OS" "Arch OS (fallback)")
    local keys=(arch arch-fallback)
    local images file old i

    mapfile -t images < <(images_of "$kind")
    mkdir -p "$entries" "${root}/usr/local/lib/arch-os" "${root}/etc/systemd/system"

    # Create boot entries
    for i in 0 1; do
        file="${entries}/${names[i]}+${BOOT_TRIES}.conf"
        {
            echo "# Written by Arch OS. The +N in the file name counts the tries left."
            echo "title   ${titles[i]}"
            echo "# Sorts before the Recovery, which sorts by its os-release ID."
            echo "sort-key ${keys[i]}"
            if [ "$kind" = "uki" ]; then
                echo "uki     ${images[i]#/boot}"
            else
                echo "linux   /vmlinuz-${KERNEL}"
                echo "initrd  /${images[i]#/boot/}"
                echo "options ${cmdline}"
            fi
        } | replace "$file"

        # Remove old entries once the new one is in place
        for old in "${entries}/${names[i]}.conf" "${entries}/${names[i]}+"*.conf; do
            [ "$old" = "$file" ] || rm -f "$old"
        done
    done

    # Create loader config
    {
        echo "# Written by Arch OS."
        echo "console-mode auto"
        echo "# The menu stays hidden, systemd-boot's default. Holding space at start shows"
        echo "# it, for the fallback entry and the Recovery."
        echo "# No default: entries sort as system, fallback, Recovery, and one out of tries"
        echo "# sorts last. A default starts regardless of its tries."
        echo "# An editable command line opens a root shell through init=/bin/sh, past the"
        echo "# password and Secure Boot. Other parameters are a Recovery job."
        echo "editor no"
    } | replace "${root}/boot/loader/loader.conf"

    # Create boot-tries service
    replace "$script" <"$(installer_data)/system/boot-tries.sh"
    chmod 755 "$script"
    {
        echo "# Written by Arch OS. After a good start, every entry gets its tries back, not"
        echo "# only the one booted."
        echo "[Unit]"
        echo "Description=Arch OS boot entries given their tries again"
        echo "Documentation=https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/"
        echo "DefaultDependencies=no"
        echo "Requires=boot-complete.target"
        echo "After=local-fs.target boot-complete.target systemd-bless-boot.service"
        echo "Conflicts=shutdown.target"
        echo "Before=shutdown.target"
        echo
        echo "[Service]"
        echo "Type=oneshot"
        echo "RemainAfterExit=yes"
        echo "ExecStart=/usr/local/lib/arch-os/boot-tries.sh /boot ${BOOT_TRIES}"
        echo
        echo "[Install]"
        echo "WantedBy=basic.target"
    } | replace "${root}/etc/systemd/system/arch-os-boot-tries.service"
    arch-chroot "$root" systemctl enable arch-os-boot-tries.service
}

# ----------------------------------------------------------------------------

# Remove the default entry an earlier system left in the firmware, it boots
# however often it fails and defeats the tries
clear_loader_default() {
    [ -e "${EFIVARS}/LoaderEntryDefault-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f" ] || return 0
    bootctl set-default '' || log_warn "firmware default boot entry not cleared"
}

# ////////////////////////////////////////////////////////////////////////////
# REGION
# ////////////////////////////////////////////////////////////////////////////

# Column $1 of data/languages for locale $2, from its own row or the one of its
# language. Not derived from the locale: de_CH has another keyboard than de.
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
# YAML | Functions called as name()
# ////////////////////////////////////////////////////////////////////////////

# The function of a setting is named after its key, the one of an action after
# its effect. A line of a list may hold value, tab, label.

# Writable disks with size and model (read-only ones are the boot areas of eMMC)
options_disks() {
    lsblk -dn -o PATH,TYPE,RO,SIZE,MODEL | awk -v live="$(live_disk)" '
        $2 != "disk" || $3 != 0 || $1 == live || $1 ~ /^\/dev\/zram/ { next }
        {
            path = $1; $1 = ""; $2 = ""; $3 = ""
            sub(/^ +/, ""); sub(/ +$/, "")
            printf "%s\t%s  %s\n", path, path, $0
        }'
}

# ----------------------------------------------------------------------------

options_keymaps() { localectl list-keymaps; }

# ----------------------------------------------------------------------------

# Networks in range in the order of iwd, known and strongest first. A name
# under two kinds of security shows once.
options_wifi_networks() {
    local station ordered

    # Print samples only
    if dry_run; then
        printf '%s\n' Home "Coffee Bar Free"
        return 0
    fi

    # Scan (refused while another scan runs, which serves as well)
    station="$(iwd_station | cut -f1)"
    busctl call "$IWD" "$station" "${IWD}.Station" Scan || true

    # Wait for the scan
    for _ in $(seq 20); do
        sleep 0.5
        [ "$(busctl --json=short get-property "$IWD" "$station" "${IWD}.Station" Scanning |
            jq .data)" = "false" ] && break
    done

    # Print names
    ordered="$(busctl --json=short call "$IWD" "$station" "${IWD}.Station" GetOrderedNetworks)"
    iwd_objects | jq -r --arg iwd "$IWD" --argjson ordered "$ordered" '.data[0] as $objects
        | $ordered.data[0][]
        | $objects[.[0]]["\($iwd).Network"].Name.data // empty' | awk '!seen[$0]++'
}

# ----------------------------------------------------------------------------

# Load the keymap at once, the next input already uses it
apply_keymap() {
    dry_run && return 0
    loadkeys "${ARCH_OS_VCONSOLE_KEYMAP:-$ARCH_OS_RECOVERY_KEYMAP}"
}

# ----------------------------------------------------------------------------

# Keymap of the interface language
prefill_keymap() {
    local keymap
    keymap="$(language_field 2 "$MODULE_LANGUAGE")"
    printf '%s' "${keymap:-us}"
}

# ----------------------------------------------------------------------------

restart_machine() { systemctl reboot; }
shut_down_machine() { systemctl poweroff; }

# ----------------------------------------------------------------------------

# Open a shell in the target with HOME, which a service lacks. Its exit status
# is the user's, not a failure.
open_shell() {
    clear
    echo "Shell in ${MNT}."
    echo "Type exit to leave."
    echo
    HOME=/root arch-chroot "$MNT" || true
}
