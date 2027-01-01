##############################################################################
# FIREWALL | firewalld with the zones public and home
##############################################################################

# Zones: docs/REFERENCE.md#firewall
# https://wiki.archlinux.org/title/Firewalld

# Install packages
chroot_pacman_install firewalld

# Enable service
arch-chroot "$MNT" systemctl enable firewalld.service

# Close ssh in public, the zone of every unmarked network (sshd accepts the
# account password)
arch-chroot "$MNT" firewall-offline-cmd --zone=public --remove-service-from-zone=ssh

# Open unprivileged ports in home, the zone of a trusted network (sharing,
# pairing and local servers need no rule each)
arch-chroot "$MNT" firewall-offline-cmd --zone=home \
    --add-port=1025-65535/tcp --add-port=1025-65535/udp
