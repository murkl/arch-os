#!/usr/bin/env bash

##############################################################################
# ARCH OS INSTALLER | Installs Arch OS with the answers of installer.conf
##############################################################################

# installer.sh              installs with installer.conf of the start directory
# installer.sh --plan       prints the tasks of that run as kind, task, title
# installer.sh --task <id>  runs one of them
#
# installer.yaml holds the questions, this script the work. Passwords come from
# ARCH_OS_PASSWORD and ARCH_OS_DISK_PASSWORD or from the terminal. Sourced, it
# only defines and exports (docs/CONTRIBUTING.md#scripts).

# shellcheck source=../runtime/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/../runtime/lib.sh"

# SCRIPT
export DONE="Arch OS installed"

# TRANSLATION (handed over by the runtime)
export DISK_ALERT="${DISK_ALERT:-Disk at risk}" # Heading of a disk warning

# DISK (smallest size in GiB per profile, docs/README.md)
export CORE_GIB=16
export DESKTOP_GIB=32

# RECOVERY (docs/REFERENCE.md#recovery-partition)
export RECOVERY_IMAGE="/opt/arch-os-recovery" # Carried by the ISO
export RECOVERY_MIB=1024                      # Twice the image, an update can grow

# RETRY (pacman's own timeout moves the download of a dead mirror to the next)
export RETRIES=5
export RETRY_WAIT=10
AUR_RETRIES=3
AUR_TIMEOUT=2700 # Seconds per build, beyond that it has hung

# ERRORS (texts under errors: in installer.yaml)
export EXIT_AUR=5 # Online, but AUR unreachable

# ////////////////////////////////////////////////////////////////////////////
# EXECUTORS
# ////////////////////////////////////////////////////////////////////////////

# A failed task ends the run, a failed optional one is passed: a package Arch
# drops costs that task, not the installation
exec_tasks() {

    # Live system & disk (partition erases, all that can fail comes before)
    task mirrors "Rank the mirrors and refresh the keyring"
    task partition "Partition and format the disk"

    # ------------------------------------------------------------------------

    # Base system (config before bootloader, the initramfs embeds modprobe.d and
    # the console keyboard)
    task pacstrap "Install the base system"
    task config "Configure the system"
    task network "Set up the hostname and network"
    task bootloader "Install the boot loader"
    if [ "$ARCH_OS_RECOVERY_ENABLED" = "true" ]; then
        task recovery "Install the Recovery"
    fi
    task user "Create the user account"

    # ------------------------------------------------------------------------

    # Features
    if [ "$ARCH_OS_CONTAINER_ENGINE" != "none" ]; then
        optional containers "Install the container engine"
    fi
    optional editor "Set up the text editor"
    if [ "$ARCH_OS_FIREWALL_ENABLED" = "true" ]; then
        task firewall "Set up the firewall"
    fi
    optional housekeeping "Set up housekeeping"
    if [ "$ARCH_OS_MULTILIB_ENABLED" = "true" ]; then
        task multilib "Enable 32-bit support"
    fi

    # AUR packages (after multilib, which upgrades the system they build on).
    # Optional, the AUR can be down for days and nothing else needs them.
    if [ "$ARCH_OS_AUR_HELPER_ENABLED" = "true" ]; then
        optional aur "Install the AUR helper"
    fi
    if [ "$ARCH_OS_BOOTSPLASH_ENABLED" = "true" ]; then
        optional bootsplash "Install the boot splash"
    fi

    optional shell "Set up the shell enhancement"
    if on_virtual_machine; then
        optional vm-guest "Install the VM guest tools"
    fi

    # ------------------------------------------------------------------------

    # Desktop
    if [ "$ARCH_OS_DESKTOP_ENABLED" = "true" ]; then
        task gnome "Install GNOME"
        if [ "$ARCH_OS_BACKUP" != "none" ]; then
            optional backup "Install the backup app"
        fi
        if [ "$ARCH_OS_BROWSER" != "none" ]; then
            optional browser "Install the web browser"
        fi

        # Files itself opens only Console. The extension comes from the AUR,
        # where the AUR helper keeps it updated.
        if [ "$ARCH_OS_TERMINAL" = "ptyxis" ] && [ "$ARCH_OS_AUR_HELPER_ENABLED" = "true" ]; then
            optional terminal "Add the terminal to Files"
        fi

        optional extras "Install the desktop extras"
        task graphics "Install the graphics drivers"
    fi

    # After the desktop its menu entry goes into
    if [ "$ARCH_OS_MANAGER_ENABLED" = "true" ]; then
        optional manager "Install the System Manager"
    fi

    # Desktop integration
    if [ "$ARCH_OS_DESKTOP_ENABLED" = "true" ]; then
        if [ "$ARCH_OS_RECOVERY_ENABLED" = "true" ]; then
            optional recovery-app "Add the Recovery to the apps"
        fi
        if [ "$ARCH_OS_SAMBA_SHARE_ENABLED" = "true" ]; then
            optional samba "Set up file sharing"
        fi
    fi

    # ------------------------------------------------------------------------

    # Finalize
    optional orphans "Remove orphaned packages"
    task snapper "Set up snapshots"

    # After every package change, it checks the final boot chain
    if secure_boot_wanted; then
        optional secure-boot "Set up Secure Boot"
    fi

    # Last, the log is complete
    task copy-config "Copy the answers and the log into the system"
}

# ////////////////////////////////////////////////////////////////////////////
# VALIDATORS
# ////////////////////////////////////////////////////////////////////////////

# Every answer the run reads, under the conditions of installer.yaml (kernel
# parameters may stay empty)
validate_properties() {
    local names=()

    # Core
    names+=(ARCH_OS_USERNAME ARCH_OS_HOSTNAME)
    names+=(ARCH_OS_LOCALE_LANG ARCH_OS_VCONSOLE_KEYMAP ARCH_OS_TIMEZONE ARCH_OS_REFLECTOR_COUNTRY)
    names+=(ARCH_OS_DISK ARCH_OS_ENCRYPTION_ENABLED)
    if [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ]; then
        names+=(ARCH_OS_DISK_PASSWORD_ENABLED ARCH_OS_SECURE_BOOT_ENABLED)
    fi

    # Features
    names+=(ARCH_OS_RECOVERY_ENABLED ARCH_OS_BOOTSPLASH_ENABLED)
    names+=(ARCH_OS_MULTILIB_ENABLED ARCH_OS_AUR_HELPER_ENABLED)
    names+=(ARCH_OS_CONTAINER_ENGINE ARCH_OS_FIREWALL_ENABLED)
    names+=(ARCH_OS_EDITOR ARCH_OS_MANAGER_ENABLED)

    # Desktop
    names+=(ARCH_OS_DESKTOP_ENABLED)
    if [ "$ARCH_OS_DESKTOP_ENABLED" = "true" ]; then
        names+=(ARCH_OS_BROWSER ARCH_OS_TERMINAL ARCH_OS_BACKUP)
        names+=(ARCH_OS_FLATPAK ARCH_OS_SAMBA_SHARE_ENABLED)
    fi

    properties_require "${names[@]}"
}

# ----------------------------------------------------------------------------

# What the machine must offer. Internet comes last, a Wi-Fi password is typed on
# the chosen keyboard.
validate_machine() {
    validate_require on_arch_live_image \
        "Arch Linux live system required. Boot from the Arch OS ISO."
    validate_require is_root \
        "Root privileges required. Log in as root and start again."
    validate_require booted_in_uefi \
        "UEFI required. Switch the firmware to UEFI mode and start again."
    validate_require secure_boot_off \
        "Secure Boot enabled. Disable it in the firmware settings and start again."
    validate_require check_online \
        "No internet connection. Plug in a cable to continue." "$EXIT_OFFLINE"
}

# ////////////////////////////////////////////////////////////////////////////
# SELECTORS
# ////////////////////////////////////////////////////////////////////////////

select_passwords() {
    echo "Installing Arch OS on ${ARCH_OS_DISK}. All data on the disk is erased."
    select_password ARCH_OS_PASSWORD "Password" new
    if [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ] &&
        [ "$ARCH_OS_DISK_PASSWORD_ENABLED" = "true" ]; then
        select_password ARCH_OS_DISK_PASSWORD "Disk password" new
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# CHROOT HELPER
# ////////////////////////////////////////////////////////////////////////////

# Run the command up to $1 times, named $2 in the log, and return its last
# status. 124 (timeout) ends it, a hung command hangs again. The command reads
# the number of the attempt from `attempt`.
process_retry() {
    local tries="$1"
    local label="$2"
    local attempt
    local status=0
    shift 2

    for ((attempt = 1; attempt <= tries; attempt++)); do

        [ "$attempt" -gt 1 ] && log_info "retry ${attempt}/${tries}: ${label}"

        # Try the command
        status=0
        "$@" || status=$?
        if [ "$status" -eq 0 ] || [ "$status" -eq 124 ]; then break; fi

        # Wait & try again
        if [ "$attempt" -lt "$tries" ]; then sleep "$RETRY_WAIT"; fi
    done

    return "$status"
}

# ----------------------------------------------------------------------------

chroot_pacman_install() {
    process_retry "$RETRIES" "pacman -S $*" chroot_pacman_attempt "$@" && return 0

    # Failed after all retries
    log_fail "pacman failed after ${RETRIES} attempts: $*"
    check_online || exit "$EXIT_OFFLINE"
    return 1
}

# ----------------------------------------------------------------------------

# A retry refreshes the databases, a package replaced on the mirrors fails the
# same way every time. With -u, as Arch supports no partial upgrade, but not
# beside a caller's own -yu: given twice, pacman downgrades.
chroot_pacman_attempt() {
    local operation="-S"
    [ "$attempt" -gt 1 ] && [[ " $* " != *" -yu "* ]] && operation="-Syu"
    arch-chroot "$MNT" pacman "$operation" --noconfirm --needed "$@"
}

# ----------------------------------------------------------------------------

# Build as the user, with passwordless sudo for pacman during the build only
chroot_aur_install() {
    local repo="$1"
    local repo_url="https://aur.archlinux.org/${repo}.git"
    local repo_tmp_dir jobs cores build sudo_until
    local status=0

    # Install packages
    chroot_pacman_install git base-devel || return

    # One compile job per GiB of RAM, more run a live system out of memory
    jobs=$(($(awk '/^MemTotal:/ { print $2 }' /proc/meminfo) / 1048576))
    cores="$(nproc)"
    [ "$jobs" -lt 1 ] && jobs=1
    [ "$jobs" -gt "$cores" ] && jobs="$cores"

    # Temp dir
    repo_tmp_dir="$(mktemp -u "/home/${ARCH_OS_USERNAME}/.aur-${repo}.XXXX")"

    # Clone AUR repo (https only, a stall ends it)
    build="rm -rf ${repo_tmp_dir}"
    build+=" && GIT_ALLOW_PROTOCOL=https git -c http.lowSpeedLimit=1024 -c http.lowSpeedTime=60"
    build+=" clone --depth 1 ${repo_url} ${repo_tmp_dir} && cd ${repo_tmp_dir}"

    # Set jobs for make (makepkg.conf overrides MAKEFLAGS from the environment)
    build+=" && mkdir -p ${repo_tmp_dir}/.config/pacman"
    build+=" && echo 'MAKEFLAGS=\"-j${jobs}\"' >${repo_tmp_dir}/.config/pacman/makepkg.conf"

    # Build package (caches stay in the temp dir, not in the new home)
    build+=" && XDG_CONFIG_HOME=${repo_tmp_dir}/.config CARGO_BUILD_JOBS=${jobs}"
    build+=" CARGO_HOME=${repo_tmp_dir}/.cargo XDG_CACHE_HOME=${repo_tmp_dir}/.cache"
    build+=" makepkg -s --noconfirm --needed"

    # Install package (makepkg -i installs all of a split one, they can clash)
    build+=" && sudo pacman -U --noconfirm --needed ./${repo}-[0-9]*.pkg.tar.zst"

    # Enable sudo without password (expires after the longest possible run, an
    # aborted one leaves no rule behind)
    sudo_until="$((AUR_RETRIES * (AUR_TIMEOUT + RETRY_WAIT)))"
    sudo_until="$(date -u -d "+${sudo_until} seconds" +%Y%m%d%H%M%SZ)"
    echo "%wheel ALL=(ALL:ALL) NOTAFTER=${sudo_until} NOPASSWD: /usr/bin/pacman" |
        sudoers_rule 99-aur-build || return

    # Build & install
    log_info "building ${repo} from the AUR with ${jobs} job(s)"
    process_retry "$AUR_RETRIES" "building ${repo} from the AUR" \
        chroot_user_run timeout "$AUR_TIMEOUT" bash -c "$build" || status=$?
    if [ "$status" -eq 124 ]; then
        log_fail "building ${repo} from the AUR stopped after $((AUR_TIMEOUT / 60)) minutes"
    fi

    # Disable sudo without password (before anything can fail)
    rm -f "${MNT}/etc/sudoers.d/99-aur-build"

    # Remove temp dir
    rm -rf "${MNT}${repo_tmp_dir}" || log_warn "build directory ${repo_tmp_dir} not removed"

    # Result
    [ "$status" -eq 0 ] && return 0
    log_fail "building ${repo} from the AUR failed"
    check_online || exit "$EXIT_OFFLINE"
    fetch_url -sI --max-time 20 https://aur.archlinux.org >/dev/null || exit "$EXIT_AUR"
    return "$status"
}

# ----------------------------------------------------------------------------

# Run the command as the user, makepkg refuses root. env -i hides the passwords
# from every build script and drops root's runtime directory.
chroot_user_run() {
    arch-chroot "$MNT" /usr/bin/runuser -u "$ARCH_OS_USERNAME" -- env -i \
        HOME="/home/${ARCH_OS_USERNAME}" USER="$ARCH_OS_USERNAME" LOGNAME="$ARCH_OS_USERNAME" \
        PATH="$PATH" LANG=C.UTF-8 "$@"
}

# ----------------------------------------------------------------------------

# Set correct home permissions (what root wrote belongs to root)
chroot_user_own() {
    arch-chroot "$MNT" chown -R "${ARCH_OS_USERNAME}:${ARCH_OS_USERNAME}" \
        "/home/${ARCH_OS_USERNAME}"
}

# ----------------------------------------------------------------------------

# The user's home, seen from the live system
user_home() { printf '%s/home/%s' "$MNT" "$ARCH_OS_USERNAME"; }

# ////////////////////////////////////////////////////////////////////////////
# CONFIG HELPER
# ////////////////////////////////////////////////////////////////////////////

# Create sudo rule $1 from stdin. One invalid file breaks all of sudo, so it is
# removed if visudo rejects it. https://wiki.archlinux.org/title/Sudo
sudoers_rule() {
    local file="${MNT}/etc/sudoers.d/${1}"
    mkdir -p "${MNT}/etc/sudoers.d"
    cat >"$file"
    chmod 0440 "$file"
    arch-chroot "$MNT" visudo -cqf "/etc/sudoers.d/${1}" && return 0

    # Rejected
    rm -f "$file"
    log_fail "sudo rule ${1} rejected and removed"
    return 1
}

# ----------------------------------------------------------------------------

# Create pacman config $1 from stdin. Each gets its own Include, a glob without
# a match stops pacman. https://man.archlinux.org/man/pacman.conf.5
pacman_include() {
    local file="/etc/pacman.d/${1}"
    cat >"${MNT}${file}"
    grep -qxF "Include = ${file}" "${MNT}/etc/pacman.conf" ||
        echo "Include = ${file}" >>"${MNT}/etc/pacman.conf"
}

# ----------------------------------------------------------------------------

# Skip service $1 offline instead of failing it
skip_offline() {
    mkdir -p "${MNT}/etc/systemd/system/${1}.d"
    {
        echo "# Written by Arch OS. Skipped instead of failed while archlinux.org is unreachable."
        echo "[Service]"
        echo "ExecCondition=/usr/bin/curl -sfI --proto =https --connect-timeout 10 --max-time 20 -o /dev/null https://archlinux.org"
    } >"${MNT}/etc/systemd/system/${1}.d/online.conf"
}

# ////////////////////////////////////////////////////////////////////////////
# HARDWARE
# ////////////////////////////////////////////////////////////////////////////

on_virtual_machine() { systemd-detect-virt -q; }

# ----------------------------------------------------------------------------

microcode() {
    if grep -q GenuineIntel /proc/cpuinfo; then
        echo intel-ucode
    elif grep -q AuthenticAMD /proc/cpuinfo; then
        echo amd-ucode
    fi
}

# ----------------------------------------------------------------------------

# Each GPU as vendor and PCI device ID split by a tab (the adapter of a virtual
# machine is none of the three)
graphics_cards() {
    local dev vendor
    for dev in /sys/bus/pci/devices/*; do
        [[ $(<"${dev}/class") == 0x03* ]] || continue
        case "$(<"${dev}/vendor")" in
        0x8086) vendor="intel" ;;
        0x1002) vendor="amd" ;;
        0x10de) vendor="nvidia" ;;
        *) continue ;;
        esac
        printf '%s\t%s\n' "$vendor" "$(<"${dev}/device")"
    done
}

# ////////////////////////////////////////////////////////////////////////////
# FIRMWARE
# ////////////////////////////////////////////////////////////////////////////

booted_in_uefi() { [ -d /sys/firmware/efi ]; }

secure_boot_off() { [ "$(efi_global SecureBoot)" != 1 ]; }

# The boot chain is signed only behind encryption
secure_boot_wanted() {
    [ "$ARCH_OS_SECURE_BOOT_ENABLED" = "true" ] && [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ]
}

# ----------------------------------------------------------------------------

# Value byte of the UEFI global variable $1, nothing if the firmware lacks it
efi_global() {
    local var="${EFIVARS}/${1}-8be4df61-93ca-11d2-aa0d-00e098032b8c"
    [ ! -r "$var" ] || od -An -t u1 -j 4 -N 1 "$var" | tr -d ' '
}

# ////////////////////////////////////////////////////////////////////////////
# REGION
# ////////////////////////////////////////////////////////////////////////////

# none is an answer and means unset
not_none() { [ "$1" = "none" ] || printf '%s' "$1"; }

# ----------------------------------------------------------------------------

# Font of the console, nothing if it keeps its own
console_font() { not_none "$(language_field 4 "$ARCH_OS_LOCALE_LANG")"; }

# ----------------------------------------------------------------------------

# Column $1 of data/countries for the territory code $2
country_field() {
    awk -F'\t' -v col="$1" -v code="$2" '
        code != "" && $1 == code { print $col }
    ' "$(installer_data)/countries"
}

# ----------------------------------------------------------------------------

# Territory code of the mirror country, it survives a renaming such as Turkey to
# Türkiye (a name missing in the table goes as typed)
mirror_country() {
    local country code
    country="$(not_none "$ARCH_OS_REFLECTOR_COUNTRY")"
    [ -n "$country" ] || return 0
    code="$(awk -F'\t' -v name="$country" '
        !/^#/ && $2 == name { print $1 }
    ' "$(installer_data)/countries")"
    printf '%s' "${code:-$country}"
}

# ----------------------------------------------------------------------------

# Console keymap $1 as "layouts variants model" (- for none), like localectl
# converts it: the first row of systemd's table that xkb knows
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
            for (i = 1; i <= n; i++) {
                known = known && (layout[i] in layouts)
                known = known && (variant[i] == "" || (layout[i] ":" variant[i]) in variants)
            }
            if (known) { print $2, $4, ($3 in models ? $3 : "-"); exit }
        }
    ' /usr/share/X11/xkb/rules/base.lst /usr/share/systemd/kbd-model-map
}

# ----------------------------------------------------------------------------

# Layouts of the desktop. A language on its own keymap takes those of
# data/languages, the console lacks some scripts: ar has us there, ara,us here.
desktop_layout() {
    local layout
    local keymap="$ARCH_OS_VCONSOLE_KEYMAP"

    if [ "$keymap" = "$(language_field 2 "$ARCH_OS_LOCALE_LANG")" ]; then
        layout="$(language_field 3 "$ARCH_OS_LOCALE_LANG")"
    else
        layout="$(converted_keymap "$keymap")"
        layout="${layout%% *}"

        # Not convertible, take the first language with this keymap
        [ -n "$layout" ] || layout="$(awk -v keymap="$keymap" '
            !/^#/ && $2 == keymap { print $3; exit }
        ' "$(installer_data)/languages")"
    fi

    printf '%s' "${layout:-us}"
}

# ----------------------------------------------------------------------------

# Variant of the converted keymap, nothing if the desktop has other layouts
desktop_variant() {
    local layout variant
    read -r layout variant _ <<<"$(converted_keymap "$ARCH_OS_VCONSOLE_KEYMAP")"
    if [ -n "$layout" ] && [ "$layout" = "$(desktop_layout)" ] && [ "$variant" != "-" ]; then
        printf '%s' "$variant"
    fi
}

# ----------------------------------------------------------------------------

# Desktop entry of the chosen browser, two differ from their package name
browser_entry() {
    case "$ARCH_OS_BROWSER" in
    "epiphany") echo "org.gnome.Epiphany.desktop" ;;
    "vivaldi") echo "vivaldi-stable.desktop" ;;
    *) echo "${ARCH_OS_BROWSER}.desktop" ;;
    esac
}

# ////////////////////////////////////////////////////////////////////////////
# YAML | Functions called as name()
# ////////////////////////////////////////////////////////////////////////////

# UTF-8 locales of glibc without @ variants (locale.gen changes by hand edits)
options_locales() {
    sed -n 's/^\([a-z]\{2,3\}\(_[A-Z]\{2\}\)\{0,1\}\)\(\.UTF-8\)\{0,1\} UTF-8$/\1/p' \
        /usr/share/i18n/SUPPORTED | sort -u
}

# ----------------------------------------------------------------------------

# Country locale of the interface language, as de_DE for de (default: en_US)
prefill_locale() {
    local lang="$MODULE_LANGUAGE"
    if [[ $lang =~ ^[a-z]{2,3}$ ]] &&
        grep -q "^${lang}_${lang^^}\(\.UTF-8\)\{0,1\} UTF-8$" /usr/share/i18n/SUPPORTED; then
        printf '%s_%s' "$lang" "${lang^^}"
        return 0
    fi
    printf 'en_US'
}

# ----------------------------------------------------------------------------

options_timezones() { timedatectl list-timezones; }

# ----------------------------------------------------------------------------

# Time zone of the chosen country (default: UTC)
prefill_timezone() {
    local locale="${ARCH_OS_LOCALE_LANG%%.*}"
    local territory=""
    local zone
    [[ $locale == *_* ]] && territory="${locale#*_}"
    zone="$(country_field 3 "$territory")"
    printf '%s' "${zone:-UTC}"
}

# ----------------------------------------------------------------------------

# Set the time zone of the live system at once, the log uses it (the hardware
# clock stays)
apply_timezone() {
    dry_run && return 0
    timedatectl set-timezone "$ARCH_OS_TIMEZONE"
}

# ----------------------------------------------------------------------------

# Countries with an Arch mirror, the others are marked with -
options_countries() {
    echo none
    awk -F'\t' '!/^#/ && $2 != "-" { print $2 }' "$(installer_data)/countries"
}

# ////////////////////////////////////////////////////////////////////////////
# START
# ////////////////////////////////////////////////////////////////////////////

# Run, not sourced.
if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
