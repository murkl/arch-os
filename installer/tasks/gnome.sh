##############################################################################
# GNOME | Desktop with login screen, services and default settings
##############################################################################

# ////////////////////////////////////////////////////////////////////////////
# PACKAGES
# ////////////////////////////////////////////////////////////////////////////

packages=()

# Packages for services enabled below
packages+=(git bluez bluez-utils avahi nss-mdns)

# Audio (pipewire-jack keeps a later install from pulling jack2, rtkit gives
# PipeWire realtime priority)
# https://wiki.archlinux.org/title/PipeWire#Installation
packages+=(pipewire pipewire-pulse wireplumber)
packages+=(pipewire-jack pipewire-alsa rtkit)

# Screen recording of the shell & power modes in Settings
packages+=(gst-plugin-pipewire power-profiles-daemon)

# Font for WebKit (pacman would pick gnu-free-fonts)
packages+=(ttf-liberation)

# Needed by gnome-shell's calendar server, comes only with apps left out below
packages+=(evolution-data-server)

# ----------------------------------------------------------------------------

# GNOME base packages
mapfile -t gnome_packages < <(arch-chroot "$MNT" pacman -Sgq gnome)
if [ "${#gnome_packages[@]}" -eq 0 ]; then
    log_fail "the gnome package group is empty"
    exit 1
fi

# Leave out (browser, terminal and system monitor are added separately)
left_out=(epiphany gnome-console gnome-system-monitor)
left_out+=(gnome-calendar gnome-maps gnome-contacts gnome-font-viewer gnome-characters)
left_out+=(gnome-clocks gnome-connections gnome-music grilo-plugins gnome-menus)
left_out+=(gnome-weather gnome-calculator gnome-logs gnome-disk-utility simple-scan)
left_out+=(baobab snapshot loupe decibels showtime papers)

# Leave out Flatpak apps (malcontent depends on it, GNOME Software is empty
# without it)
[ "$ARCH_OS_FLATPAK" = "none" ] && left_out+=(malcontent)
[ "$ARCH_OS_FLATPAK" = "gnome-software" ] || left_out+=(gnome-software)

# Filter before the install, left out packages are never downloaded
mapfile -t gnome_packages < <(
    printf '%s\n' "${gnome_packages[@]}" | grep -vxF -f <(printf '%s\n' "${left_out[@]}")
)
packages+=("${gnome_packages[@]}")

# ----------------------------------------------------------------------------

# Flatpak (ships the Flathub remote, https://wiki.archlinux.org/title/Flatpak)
[ "$ARCH_OS_FLATPAK" = "none" ] || packages+=(flatpak)
[ "$ARCH_OS_FLATPAK" = "bazaar" ] && packages+=(bazaar)

# No PackageKit, Arch builds GNOME Software without it, only pacman changes the
# system. https://wiki.archlinux.org/title/Pacman/Tips_and_tricks#Graphical

# Firmware updates (GNOME Firmware if GNOME Software does not handle them)
packages+=(fwupd)
[ "$ARCH_OS_FLATPAK" = "gnome-software" ] || packages+=(gnome-firmware)

# Extensions app (outside the gnome group since GNOME 51)
packages+=(gnome-extensions-app)

# Terminal (not in an optional task, no desktop comes without one)
packages+=("$ARCH_OS_TERMINAL")

# Monospace font with the glyphs of the shell prompt
packages+=(ttf-firacode-nerd)

# System monitor (shows GPUs and batteries)
packages+=(resources)

# Installing packages together (preventing conflicts: jack2 and pipewire-jack)
chroot_pacman_install "${packages[@]}"

# ////////////////////////////////////////////////////////////////////////////
# NAME RESOLUTION
# ////////////////////////////////////////////////////////////////////////////

# Resolve <name>.local of printers and shares (edited in place, glibc reads no
# drop-in)
# https://wiki.archlinux.org/title/Avahi#Hostname_resolution
nsswitch="${MNT}/etc/nsswitch.conf"
if ! grep -q 'mdns_minimal' "$nsswitch"; then
    sed -i '/^hosts:/ s/\bresolve\b/mdns_minimal [NOTFOUND=return] resolve/' "$nsswitch"
    grep -q 'mdns_minimal' "$nsswitch" ||
        log_warn "unexpected hosts line in /etc/nsswitch.conf, .local names do not resolve"
fi

# ////////////////////////////////////////////////////////////////////////////
# LOGIN SCREEN
# ////////////////////////////////////////////////////////////////////////////

# Enable autologin if the LUKS passphrase is the account's password (pam_gdm
# passes it on to the keyring)
# https://wiki.archlinux.org/title/GNOME/Keyring#PAM_step
if [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ] &&
    [ "$ARCH_OS_DISK_PASSWORD_ENABLED" != "true" ]; then
    mkdir -p "${MNT}/etc/gdm"
    {
        echo "# Written by Arch OS. The LUKS passphrase at boot stands in for the login."
        echo "[daemon]"
        echo "AutomaticLoginEnable=True"
        echo "AutomaticLogin=${ARCH_OS_USERNAME}"
    } >"${MNT}/etc/gdm/custom.conf"
fi

# ////////////////////////////////////////////////////////////////////////////
# ENVIRONMENT
# ////////////////////////////////////////////////////////////////////////////

# Set environment
mkdir -p "${MNT}/etc/environment.d"
# shellcheck disable=SC2016
{
    echo '# Written by Arch OS.'
    echo 'PATH="${PATH}:${HOME}/.local/bin"'
} >"${MNT}/etc/environment.d/60-arch-os.conf"

# Set git-credential-libsecret (credentials in the keyring, not in a plain file)
arch-chroot "$MNT" git config --system credential.helper \
    /usr/lib/git-core/git-credential-libsecret

# ////////////////////////////////////////////////////////////////////////////
# KEYBOARD
# ////////////////////////////////////////////////////////////////////////////

layout="$(desktop_layout)"
variant="$(desktop_variant)"

# Model of the console keyboard, jp106 and abnt2 have keys pc105 lacks
read -r _ _ model <<<"$(converted_keymap "$ARCH_OS_VCONSOLE_KEYMAP")"
if [ -z "$model" ] || [ "$model" = "-" ]; then
    model="pc105"
fi

# Set keyboard layout for GDM (the session reads the dconf default below)
# https://wiki.archlinux.org/title/Xorg/Keyboard_configuration
mkdir -p "${MNT}/etc/X11/xorg.conf.d"
{
    echo '# Written by Arch OS.'
    echo 'Section "InputClass"'
    echo '    Identifier "system-keyboard"'
    echo '    MatchIsKeyboard "yes"'
    echo '    Option "XkbLayout" "'"${layout}"'"'
    echo '    Option "XkbModel" "'"${model}"'"'
    echo '    Option "XkbVariant" "'"${variant}"'"'
    echo 'EndSection'
} >"${MNT}/etc/X11/xorg.conf.d/00-keyboard.conf"

# ////////////////////////////////////////////////////////////////////////////
# SERVICES
# ////////////////////////////////////////////////////////////////////////////

# Enable login screen
arch-chroot "$MNT" systemctl enable gdm.service

# Count a boot as good once a graphical session is up. A desktop that never
# starts falls through to the fallback entry, then to the Recovery
# (docs/REFERENCE.md#fallback).
install -D -m 755 "$(installer_data)/system/session-up.sh" \
    "${MNT}/usr/local/lib/arch-os/session-up.sh"
{
    echo '# Written by Arch OS.'
    echo '[Unit]'
    echo 'Description=Arch OS start counted once the session in front is up'
    echo 'Documentation=https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/'
    echo '# Without a display manager there is no session to wait for.'
    echo 'ConditionPathExists=/etc/systemd/system/display-manager.service'
    echo 'Before=boot-complete.target'
    echo
    echo '[Service]'
    echo 'Type=oneshot'
    echo 'RemainAfterExit=yes'
    echo 'ExecStart=/usr/local/lib/arch-os/session-up.sh 300'
    echo
    echo '[Install]'
    echo 'RequiredBy=boot-complete.target'
} >"${MNT}/etc/systemd/system/arch-os-session-up.service"
arch-chroot "$MNT" systemctl enable arch-os-session-up.service

# Enable desktop services
arch-chroot "$MNT" systemctl enable bluetooth.service             # Bluetooth
arch-chroot "$MNT" systemctl enable avahi-daemon                  # Network browsing service
arch-chroot "$MNT" systemctl enable power-profiles-daemon.service # Power modes

# Allow mDNS in public (replies arrive as multicast the firewall cannot match)
if [ "$ARCH_OS_FIREWALL_ENABLED" = "true" ]; then
    arch-chroot "$MNT" firewall-offline-cmd --zone=public --add-service=mdns
fi

# Enable firmware metadata refresh (https://wiki.archlinux.org/title/Fwupd)
arch-chroot "$MNT" systemctl enable fwupd-refresh.timer

# ----------------------------------------------------------------------------

# Out of memory killer: one app ends instead of the desktop freezing, GNOME runs
# each in its own scope
mkdir -p "${MNT}/etc/systemd/system/-.slice.d" "${MNT}/etc/systemd/system/user@.service.d"
{
    echo '# Written by Arch OS. As systemd-oomd(8) recommends.'
    echo '[Slice]'
    echo 'ManagedOOMSwap=kill'
} >"${MNT}/etc/systemd/system/-.slice.d/10-arch-os.conf"
{
    echo "# Written by Arch OS. As systemd-oomd(8) recommends, with Fedora's limit."
    echo "[Service]"
    echo "ManagedOOMMemoryPressure=kill"
    echo "ManagedOOMMemoryPressureLimit=50%"
} >"${MNT}/etc/systemd/system/user@.service.d/10-arch-os.conf"
arch-chroot "$MNT" systemctl enable systemd-oomd.service

# Enable SSH agent (https://wiki.archlinux.org/title/GNOME/Keyring#SSH_keys)
arch-chroot "$MNT" systemctl --global enable gcr-ssh-agent.socket

# ////////////////////////////////////////////////////////////////////////////
# APPLICATIONS
# ////////////////////////////////////////////////////////////////////////////

# Hide applications desktop icons (/usr/local/share masks /usr/share). Papers is
# left out, but still a dependency of sushi.
# https://specifications.freedesktop.org/desktop-entry-spec/latest/recognized-keys.html
hidden=(qv4l2 qvidcap lstopo cups btop)
hidden+=(org.gnome.Papers)

applications="${MNT}/usr/local/share/applications"
mkdir -p "$applications"
for name in "${hidden[@]}"; do
    {
        echo "# Written by Arch OS. Masks the package's entry of the same name."
        echo "# GLib skips an entry whose Exec program is missing and lists the package's."
        echo "[Desktop Entry]"
        echo "Type=Application"
        echo "Name=${name}"
        echo "Exec=false"
        echo "Hidden=true"
    } >"${applications}/${name}.desktop"
done

# ----------------------------------------------------------------------------

# Show Ptyxis as Terminal, its GenericName holds the word in every language
if [ "$ARCH_OS_TERMINAL" = "ptyxis" ]; then
    ptyxis="org.gnome.Ptyxis.desktop"
    {
        echo "# Written by Arch OS. Masks the package's entry of the same name."
        sed -e '1,/^\[Desktop Action/{' -e '/^Name[=[]/d; s/^GenericName/Name/' \
            -e 's/^Icon=.*/Icon=org.gnome.Console/' -e '}' \
            "${MNT}/usr/share/applications/${ptyxis}"
    } >"${applications}/${ptyxis}"

    # Add icon of GNOME Console (from its package, downloaded only)
    icon="share/icons/hicolor/scalable/apps/org.gnome.Console.svg"
    chroot_pacman_install -w -dd gnome-console
    mkdir -p "${MNT}/usr/local/${icon%/*}"
    bsdtar -xOf "$MNT"/var/cache/pacman/pkg/gnome-console-[0-9]*.pkg.tar.zst "usr/${icon}" \
        >"${MNT}/usr/local/${icon}"
fi

# ////////////////////////////////////////////////////////////////////////////
# SETTINGS
# ////////////////////////////////////////////////////////////////////////////

# Defaults each account can override
# https://help.gnome.org/admin/system-admin-guide/stable/dconf-custom-defaults.html
defaults="${MNT}/etc/dconf/db/local.d"
mkdir -p "${MNT}/etc/dconf/profile" "$defaults"

# Create dconf profile
{
    echo '# Written by Arch OS.'
    echo 'user-db:user'
    echo 'system-db:local'
} >"${MNT}/etc/dconf/profile/user"

# ----------------------------------------------------------------------------

# Set input sources, one per layout with the variant at the same place: ru,us
# and phonetic give ru+phonetic and us
IFS=, read -ra layouts <<<"$layout"
IFS=, read -ra variants <<<"$variant"
sources=""
for i in "${!layouts[@]}"; do
    source="${layouts[i]}"
    if [ -n "${variants[i]:-}" ]; then
        source+="+${variants[i]}"
    fi
    sources="${sources:+${sources}, }('xkb', '${source}')"
done
{
    echo "# Written by Arch OS."
    echo "[org/gnome/desktop/input-sources]"
    echo "sources=[${sources}]"
} >"${defaults}/10-arch-os-keyboard"

# ----------------------------------------------------------------------------

# Favorite apps
favorites=()
[ "$ARCH_OS_MANAGER_ENABLED" = "true" ] && favorites+=(system-manager.desktop)
case "$ARCH_OS_TERMINAL" in
"ptyxis") favorites+=(org.gnome.Ptyxis.desktop) ;;
"gnome-console") favorites+=(org.gnome.Console.desktop) ;;
esac
[ "$ARCH_OS_BROWSER" != "none" ] && favorites+=("$(browser_entry)")
favorites+=(org.gnome.Nautilus.desktop)
case "$ARCH_OS_FLATPAK" in
"gnome-software") favorites+=(org.gnome.Software.desktop) ;;
"bazaar") favorites+=(io.github.kolunmi.Bazaar.desktop) ;;
esac
favorites+=(org.gnome.Settings.desktop)
favorite_apps="$(printf "'%s', " "${favorites[@]}")"

# Set favorites, app folders, theming, input sources, file chooser & keybindings.
# GNOME fills its own folders only where none is set, an empty one stays hidden
# (gnome-shell 51, appDisplay.js).
{
    echo "# Written by Arch OS."
    echo "[org/gnome/shell]"
    echo "favorite-apps=[${favorite_apps%, }]"
    echo
    echo "[org/gnome/desktop/app-folders]"
    echo "folder-children=['System']"
    echo
    echo "[org/gnome/desktop/interface]"
    echo "gtk-theme='adw-gtk3'"
    echo "accent-color='slate'"
    echo "monospace-font-name='FiraCode Nerd Font 11'"
    echo
    echo "[org/gnome/desktop/input-sources]"
    echo "show-all-sources=true"
    echo
    echo "[org/gtk/settings/file-chooser]"
    echo "sort-directories-first=true"
    echo
    echo "[org/gnome/desktop/wm/keybindings]"
    echo "close=['<Super>q']"
    echo "show-desktop=['<Super>d']"
    echo "toggle-fullscreen=['<Super>F11']"
} >"${defaults}/20-arch-os-extras"

arch-chroot "$MNT" dconf update
