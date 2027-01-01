##############################################################################
# USER | User account with sudo
##############################################################################

# Create new user
arch-chroot "$MNT" useradd -m -G wheel -s /bin/bash "$ARCH_OS_USERNAME"

# Create user dirs
mkdir -p "$(user_home)/.config" "$(user_home)/.local/share"
chroot_user_own

# Allow users in group wheel to use sudo
{
    echo '# Written by Arch OS.'
    echo '%wheel ALL=(ALL:ALL) ALL'
} | sudoers_rule 10-wheel

# Change password (root stays locked, docs/REFERENCE.md#accounts)
echo "${ARCH_OS_USERNAME}:${ARCH_OS_PASSWORD}" | arch-chroot "$MNT" chpasswd
