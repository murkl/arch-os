##############################################################################
# BOOTSPLASH | Plymouth with the Arch OS theme
##############################################################################

# Install packages (https://wiki.archlinux.org/title/Plymouth)
chroot_pacman_install plymouth

# Configure mkinitcpio (after base and systemd in the hooks of the bootloader)
mkdir -p "${MNT}/etc/mkinitcpio.conf.d"
# shellcheck disable=SC2016
{
    echo '# Written by Arch OS.'
    echo 'HOOKS=("${HOOKS[@]:0:2}" plymouth "${HOOKS[@]:2}")'
} >"${MNT}/etc/mkinitcpio.conf.d/20-plymouth.conf"

# Install & set theme (in a subshell, an unreachable AUR ends the shell). Not
# with -R, which always exits 0.
failed=0
(chroot_aur_install plymouth-theme-arch-os) || failed=$?
if [ "$failed" -eq 0 ]; then
    arch-chroot "$MNT" plymouth-set-default-theme arch-os
fi

# Rebuild initial ram disk (also without the theme, no image lacks the hook)
arch-chroot "$MNT" mkinitcpio -P

# Result
[ "$failed" -eq 0 ] || exit "$failed"
