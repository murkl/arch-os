# The gnome task leaves Console out, so only the chosen terminal is installed.
chroot_pacman_install "$ARCH_OS_TERMINAL"

# Files offers only Console in its menu. The extension comes only with the AUR
# helper, which keeps it updated.
if [ "$ARCH_OS_TERMINAL" = "ptyxis" ] && [ "$ARCH_OS_AUR_HELPER_ENABLED" = "true" ]; then
    chroot_aur_install nautilus-open-any-terminal
    # No shortcut: with 0.8.2 it opens the folder of the last right-click.
    cat >"${MNT}/etc/dconf/db/local.d/40-arch-os-terminal" <<'CONF'
# Written by Arch OS. A tab in the open Ptyxis window.
[com/github/stunkymonkey/nautilus-open-any-terminal]
terminal='ptyxis'
new-tab=true
use-generic-terminal-name=true
keybindings=''
CONF
    arch-chroot "$MNT" dconf update
fi
