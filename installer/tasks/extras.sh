##############################################################################
# EXTRAS | Codecs, fonts, printing and tools for the desktop
##############################################################################

packages=()

# Browser extensions & printing
# https://wiki.archlinux.org/title/GNOME#Extensions
packages+=(gnome-browser-connector cups)

# xdg-open for programs from outside GNOME
packages+=(xdg-utils)

# Networking (NetworkManager handles WireGuard itself)
packages+=(rsync networkmanager-openvpn)

# AUR builds, file systems & archives
packages+=(base-devel inetutils)
packages+=(ntfsprogs exfatprogs nfs-utils)
packages+=(7zip zip unzip unrar wget jq)

# Codecs (GPU decoding through gst-plugin-va)
# https://wiki.archlinux.org/title/Codecs_and_containers
packages+=(ffmpeg gstreamer gst-libav gst-plugin-va)
packages+=(gst-plugins-good gst-plugins-bad gst-plugins-ugly)

# Optimization
packages+=(gamemode)
[ "$ARCH_OS_MULTILIB_ENABLED" = "true" ] && packages+=(lib32-gamemode)

# Fonts (all scripts and emoji)
packages+=(noto-fonts noto-fonts-cjk noto-fonts-emoji ttf-dejavu)

# Theming (the GTK 3 theme set by the gnome task)
packages+=(adw-gtk-theme)

# Install packages
chroot_pacman_install "${packages[@]}"

# ----------------------------------------------------------------------------

# Add user to gamemode group (no others, logind grants audio, video and input)
# https://wiki.archlinux.org/title/Users_and_groups#Pre-systemd_groups
arch-chroot "$MNT" gpasswd -a "$ARCH_OS_USERNAME" gamemode

# Enable services
arch-chroot "$MNT" systemctl enable cups.socket # Printer
