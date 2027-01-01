##############################################################################
# TERMINAL | Open Ptyxis from Files
##############################################################################

# Create config (before the package, it also works if that is installed later)
{
    echo '# Written by Arch OS. A tab in the open Ptyxis window.'
    echo '[com/github/stunkymonkey/nautilus-open-any-terminal]'
    echo "terminal='ptyxis'"
    echo 'new-tab=true'
    echo 'use-generic-terminal-name=true'
} >"${MNT}/etc/dconf/db/local.d/40-arch-os-terminal"
arch-chroot "$MNT" dconf update

# Install extension (https://github.com/Stunkymonkey/nautilus-open-any-terminal)
chroot_aur_install nautilus-open-any-terminal
