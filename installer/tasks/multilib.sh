##############################################################################
# MULTILIB | 32-bit support
##############################################################################

# Enable multilib (before every task that installs lib32 packages)
# https://wiki.archlinux.org/title/Official_repositories#multilib
{
    echo '# Written by Arch OS. Included from /etc/pacman.conf.'
    echo '[multilib]'
    echo 'Include = /etc/pacman.d/mirrorlist'
} | pacman_include arch-os-multilib.conf

# Refresh databases & upgrade
chroot_pacman_install -yu
