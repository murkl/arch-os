# ─── Packages ──────────────────────────────────────────────────────────────
#
# One transaction: pacman resolves packages that replace each other, such as
# pipewire-jack and jack2, only within one.

# Listed explicitly, since services below are enabled for them.
# https://wiki.archlinux.org/title/PipeWire#Installation
packages=(git bluez bluez-utils avahi nss-mdns pipewire pipewire-pulse wireplumber)

# A JACK provider, so a later install such as GNOME Boxes (via qemu-desktop)
# pulls no jack2. ALSA programs through PipeWire too.
packages+=(pipewire-jack pipewire-alsa)

# Realtime priority for PipeWire, which otherwise warns at every login.
packages+=(rtkit)

# The shell's own screen recording and the power modes in Settings.
# https://wiki.archlinux.org/title/GNOME
packages+=(gst-plugin-pipewire power-profiles-daemon)

# WebKit asks for any ttf-font, and pacman would pick gnu-free-fonts by itself.
packages+=(ttf-liberation)

# gnome-shell's calendar server links against it, but Arch pulls it in only
# through apps the slim desktop leaves out.
packages+=(evolution-data-server)

# Bazaar builds on Flatpak, the same condition as its setting.
bazaar=false
[ "$ARCH_OS_FLATPAK_ENABLED" = "true" ] && [ "$ARCH_OS_BAZAAR_ENABLED" = "true" ] && bazaar=true

# Filtered before the install, so left-out members are never downloaded.
mapfile -t desktop < <(arch-chroot "$MNT" pacman -Sgq gnome)
[ "${#desktop[@]}" -gt 0 ] || {
    echo "the gnome package group is empty" >&2
    exit 1
}
# Members never installed. A dependency of another member still arrives. The
# browser and terminal tasks install the chosen ones, GNOME Web and Console
# included. Resources replaces System Monitor.
left_out=(epiphany gnome-console gnome-system-monitor)
# Malcontent depends on Flatpak.
[ "$ARCH_OS_FLATPAK_ENABLED" = "true" ] || left_out+=(malcontent)
[ "$bazaar" = "true" ] && left_out+=(gnome-software)
[ "$ARCH_OS_DESKTOP_SLIM_ENABLED" = "true" ] && left_out+=(gnome-calendar gnome-maps gnome-contacts
    gnome-font-viewer gnome-characters gnome-clocks gnome-connections gnome-music grilo-plugins gnome-menus
    gnome-weather gnome-calculator gnome-logs gnome-disk-utility simple-scan baobab snapshot loupe decibels
    showtime papers)
mapfile -t desktop < <(printf '%s\n' "${desktop[@]}" | grep -vxF -f <(printf '%s\n' "${left_out[@]}"))
# No PackageKit: Arch builds GNOME Software without it, so only pacman changes
# the system.
# https://wiki.archlinux.org/title/Pacman/Tips_and_tricks#Graphical
packages+=("${desktop[@]}")

# Bazaar installs Flatpaks only, so GNOME Firmware takes over the firmware
# updates of GNOME Software.
[ "$bazaar" = "true" ] && packages+=(bazaar gnome-firmware)

# Outside the gnome group since GNOME 51.
packages+=(gnome-extensions-app)

# Shows GPUs and batteries, which System Monitor lacks.
packages+=(resources)

chroot_pacman_install "${packages[@]}"

# ─── Name Resolution ───────────────────────────────────────────────────────
#
# <name>.local for printers, shares and other machines. Edited in place, since
# glibc reads no drop-in. https://wiki.archlinux.org/title/Avahi#Hostname_resolution
nsswitch="${MNT}/etc/nsswitch.conf"
if ! grep -q 'mdns_minimal' "$nsswitch"; then
    sed -i '/^hosts:/ s/\bresolve\b/mdns_minimal [NOTFOUND=return] resolve/' "$nsswitch"
    grep -q 'mdns_minimal' "$nsswitch" ||
        echo "unexpected hosts line in /etc/nsswitch.conf, .local names do not resolve" >&2
fi

# ─── Login Screen ──────────────────────────────────────────────────────────
#
# Automatic login only where the LUKS passphrase is the account's password,
# which pam_gdm passes on to the keyring. Otherwise the file stays gdm's.
# https://wiki.archlinux.org/title/GNOME/Keyring#PAM_step
if [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ] && [ "$ARCH_OS_DISK_PASSWORD_ENABLED" != "true" ]; then
    mkdir -p "${MNT}/etc/gdm"
    cat >"${MNT}/etc/gdm/custom.conf" <<EOF
# Written by Arch OS. The LUKS passphrase at boot stands in for the login.
[daemon]
AutomaticLoginEnable=True
AutomaticLogin=${ARCH_OS_USERNAME}
EOF
    # Autologin starts the session before DHCP, so apps and extensions fail their first lookup and
    # several never retry. The dash ignores the timeout, offline gdm starts as before.
    mkdir -p "${MNT}/etc/systemd/system/gdm.service.d"
    cat >"${MNT}/etc/systemd/system/gdm.service.d/network.conf" <<'EOF'
# Written by Arch OS.
[Unit]
After=NetworkManager.service

[Service]
ExecStartPre=-/usr/bin/nm-online -s -q -t 15
EOF
fi

# ─── Environment ───────────────────────────────────────────────────────────

mkdir -p "${MNT}/etc/environment.d"
cat >"${MNT}/etc/environment.d/60-arch-os.conf" <<'EOF'
# Written by Arch OS.
PATH="${PATH}:${HOME}/.local/bin"
EOF

# Git credentials in the keyring instead of a plain file.
arch-chroot "$MNT" git config --system credential.helper /usr/lib/git-core/git-credential-libsecret

# ─── Keyboard ──────────────────────────────────────────────────────────────
#
# GDM reads this file through localed, the session the dconf default below,
# both with the same layout. https://wiki.archlinux.org/title/Xorg/Keyboard_configuration
layout="$(desktop_layout)"
variant="$(resolved "$ARCH_OS_DESKTOP_KEYBOARD_VARIANT" auto_variant)"
# The console keyboard's model as localectl converts it, since jp106 and abnt2
# have keys xkb's default pc105 lacks.
read -r _ _ model <<<"$(converted_keymap "$ARCH_OS_VCONSOLE_KEYMAP")"
if [ -z "$model" ] || [ "$model" = - ]; then
    model=pc105
fi
mkdir -p "${MNT}/etc/X11/xorg.conf.d"
cat >"${MNT}/etc/X11/xorg.conf.d/00-keyboard.conf" <<EOF
# Written by Arch OS.
Section "InputClass"
    Identifier "system-keyboard"
    MatchIsKeyboard "yes"
    Option "XkbLayout" "${layout}"
    Option "XkbModel" "${model}"
    Option "XkbVariant" "${variant}"
EndSection
EOF

# ─── Services ──────────────────────────────────────────────────────────────

arch-chroot "$MNT" systemctl enable gdm.service

# A boot counts as good only once a graphical session is up. A desktop that
# never starts falls through to the fallback entry, then the Recovery:
# docs/REFERENCE.md#fallback
install -D -m 755 "$(installer_data)/session-up.sh" "${MNT}/usr/local/lib/arch-os/session-up.sh"
cat >"${MNT}/etc/systemd/system/arch-os-session-up.service" <<'EOF'
# Written by Arch OS.
[Unit]
Description=Arch OS start counted once the session in front is up
Documentation=https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/
# Without a display manager there is no session to wait for.
ConditionPathExists=/etc/systemd/system/display-manager.service
Before=boot-complete.target

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/local/lib/arch-os/session-up.sh 300

[Install]
RequiredBy=boot-complete.target
EOF
arch-chroot "$MNT" systemctl enable arch-os-session-up.service

arch-chroot "$MNT" systemctl enable bluetooth.service
arch-chroot "$MNT" systemctl enable avahi-daemon
arch-chroot "$MNT" systemctl enable power-profiles-daemon.service

# mDNS replies arrive as multicast the firewall cannot match to a query, so
# public lets them in. Nothing leaks that avahi does not announce anyway.
if [ "$ARCH_OS_FIREWALL_ENABLED" = "true" ]; then
    arch-chroot "$MNT" firewall-offline-cmd --zone=public --add-service=mdns
fi

# fwupd ships its refresh timer off, which leaves its metadata stale. Here where
# GNOME Firmware brings it, the extras task enables it for its own.
# Tested inside the new system: from outside, an absolute link in its /usr/bin
# resolves into the live system. https://wiki.archlinux.org/title/Fwupd
if arch-chroot "$MNT" test -x /usr/bin/fwupdmgr; then
    arch-chroot "$MNT" systemctl enable fwupd-refresh.timer
fi

# Out of memory, one app ends instead of the desktop freezing, since GNOME runs
# each app in its own scope. Placed as systemd-oomd(8) recommends, with Fedora's
# limit for the session.
mkdir -p "${MNT}/etc/systemd/system/-.slice.d" "${MNT}/etc/systemd/system/user@.service.d"
cat >"${MNT}/etc/systemd/system/-.slice.d/10-arch-os.conf" <<'EOF'
# Written by Arch OS. As systemd-oomd(8) recommends.
[Slice]
ManagedOOMSwap=kill
EOF
cat >"${MNT}/etc/systemd/system/user@.service.d/10-arch-os.conf" <<'EOF'
# Written by Arch OS. As systemd-oomd(8) recommends, with Fedora's limit.
[Service]
ManagedOOMMemoryPressure=kill
ManagedOOMMemoryPressureLimit=50%
EOF
arch-chroot "$MNT" systemctl enable systemd-oomd.service

# gcr ships its SSH agent off.
# https://wiki.archlinux.org/title/GNOME/Keyring#SSH_keys
arch-chroot "$MNT" systemctl --global enable gcr-ssh-agent.socket

# ─── Application List ──────────────────────────────────────────────────────
#
# /usr/local/share comes before /usr/share, so these entries mask the packages'.
# https://specifications.freedesktop.org/desktop-entry-spec/latest/recognized-keys.html

apps="${MNT}/usr/local/share/applications"
mkdir -p "$apps"
hidden=(qv4l2 qvidcap lstopo)
# Left out of the group, but still a dependency of sushi's previews.
[ "$ARCH_OS_DESKTOP_SLIM_ENABLED" = "true" ] && hidden+=(org.gnome.Papers)
[ "$ARCH_OS_DESKTOP_EXTRAS_ENABLED" = "true" ] && hidden+=(cups)
[ "$ARCH_OS_SHELL_ENHANCEMENT_ENABLED" = "true" ] && hidden+=(btop)
for name in "${hidden[@]}"; do
    cat >"${apps}/${name}.desktop" <<EOF
# Written by Arch OS. Masks the package's entry of the same name.
# GLib skips an entry whose Exec program is missing and lists the package's.
[Desktop Entry]
Type=Application
Name=${name}
Exec=false
Hidden=true
EOF
done

# ─── Settings ──────────────────────────────────────────────────────────────
#
# Defaults each account can override, as dconf keyfiles with a profile that
# reads them. https://help.gnome.org/admin/system-admin-guide/stable/dconf-custom-defaults.html

defaults="${MNT}/etc/dconf/db/local.d"
mkdir -p "${MNT}/etc/dconf/profile" "$defaults"
cat >"${MNT}/etc/dconf/profile/user" <<'EOF'
# Written by Arch OS.
user-db:user
system-db:local
EOF

# One input source per layout, with the variant at the same place: ru,us and
# phonetic give ru+phonetic and us.
IFS=, read -ra layouts <<<"$layout"
IFS=, read -ra variants <<<"$variant"
sources=""
for i in "${!layouts[@]}"; do
    entry="${layouts[i]}"
    if [ -n "${variants[i]:-}" ]; then
        entry="${entry}+${variants[i]}"
    fi
    sources="${sources:+${sources}, }('xkb', '${entry}')"
done
cat >"${defaults}/10-arch-os-keyboard" <<EOF
# Written by Arch OS.
[org/gnome/desktop/input-sources]
sources=[${sources}]
EOF

if [ "$ARCH_OS_DESKTOP_EXTRAS_ENABLED" = "true" ]; then
    dock=()
    [ "$ARCH_OS_MANAGER_ENABLED" = "true" ] && dock+=(system-manager.desktop)
    case "$ARCH_OS_TERMINAL" in
    ptyxis) dock+=(org.gnome.Ptyxis.desktop) ;;
    gnome-console) dock+=(org.gnome.Console.desktop) ;;
    esac
    [ "$ARCH_OS_BROWSER" != "none" ] && dock+=("$(browser_entry)")
    store=org.gnome.Software.desktop
    [ "$bazaar" = "true" ] && store=io.github.kolunmi.Bazaar.desktop
    dock+=(org.gnome.Nautilus.desktop "$store" org.gnome.Settings.desktop)
    favorites="$(printf "'%s', " "${dock[@]}")"
    cat >"${defaults}/20-arch-os-extras" <<EOF
# Written by Arch OS.
[org/gnome/shell]
favorite-apps=[${favorites%, }]

[org/gnome/desktop/interface]
gtk-theme='adw-gtk3'
accent-color='slate'
font-antialiasing='rgba'

[org/gnome/desktop/input-sources]
show-all-sources=true

[org/gtk/settings/file-chooser]
sort-directories-first=true

[org/gnome/desktop/wm/keybindings]
close=['<Super>q']
show-desktop=['<Super>d']
toggle-fullscreen=['<Super>F11']
EOF
fi

# A font with the glyphs of the shell enhancement's prompt.
if [ "$ARCH_OS_SHELL_ENHANCEMENT_ENABLED" = "true" ]; then
    cat >"${defaults}/30-arch-os-shell" <<'EOF'
# Written by Arch OS. A Nerd Font for the prompt's glyphs.
[org/gnome/desktop/interface]
monospace-font-name='FiraCode Nerd Font 11'
EOF
fi

arch-chroot "$MNT" dconf update
