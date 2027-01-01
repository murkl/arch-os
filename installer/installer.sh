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

# shellcheck source=../runtime/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/../runtime/lib.sh"

# ////////////////////////////////////////////////////////////////////////////
# THE RUN
# ////////////////////////////////////////////////////////////////////////////

export DONE="Arch OS installed"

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
    if on_virtual_machine; then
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
# BEFORE THE RUN
# ////////////////////////////////////////////////////////////////////////////

# Every answer the run reads, under the conditions installer.yaml asks it. Kernel
# parameters may stay empty.
check_answers() {
    local names=(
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

    # The new system keeps a copy of the file.
    need_answers "${names[@]}"
}

# What the machine must offer. The first no ends the run. Internet last, after
# the keyboard a Wi-Fi password is typed on.
check_machine() {
    require on_arch_live_image "Arch Linux live system required. Boot from the Arch OS ISO."
    require is_root "Root privileges required. Log in as root and start again."
    require booted_in_uefi "UEFI required. Switch the firmware to UEFI mode and start again."
    require secure_boot_off "Secure Boot enabled. Disable it in the firmware settings and start again."
    require check_online "No internet connection. Plug in a cable to continue." "$EXIT_OFFLINE"
}

ask_passwords() {
    echo "Installing Arch OS on ${ARCH_OS_DISK}. All data on the disk is erased."
    ask_password ARCH_OS_PASSWORD "Password" new
    if [ "$ARCH_OS_ENCRYPTION_ENABLED" = true ] && [ "$ARCH_OS_DISK_PASSWORD_ENABLED" = true ]; then
        ask_password ARCH_OS_DISK_PASSWORD "Disk password" new
    fi
}

# ////////////////////////////////////////////////////////////////////////////
# THE ERRORS
# ////////////////////////////////////////////////////////////////////////////

# Exit codes described under errors: in installer.yaml, beside EXIT_OFFLINE.
export EXIT_AUR=5 # online, AUR unreachable

# ////////////////////////////////////////////////////////////////////////////
# REGION
# ////////////////////////////////////////////////////////////////////////////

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

# The value byte of UEFI global variable $1, such as SecureBoot. Nothing where
# the firmware lacks it.
efi_global() {
    local var="${EFIVARS}/${1}-8be4df61-93ca-11d2-aa0d-00e098032b8c"
    [ ! -r "$var" ] || od -An -t u1 -j 4 -N 1 "$var" | tr -d ' '
}

# The smallest disk in GiB per profile, as docs/README.md names it. The Installer
# refuses a smaller one.
export CORE_GIB=16
export DESKTOP_GIB=32

# The Recovery image the ISO carries beside the Installer:
# docs/REFERENCE.md#recovery-partition
export RECOVERY_IMAGE=/opt/arch-os-recovery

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

on_virtual_machine() { systemd-detect-virt -q; }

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
