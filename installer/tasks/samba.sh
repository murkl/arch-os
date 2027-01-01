##############################################################################
# SAMBA | Home and public share
##############################################################################

# https://wiki.archlinux.org/title/Samba

# Install packages (wsdd for the network view of Windows)
chroot_pacman_install samba wsdd

# Create samba config (write access only for the user, everyone else could fill
# the public share)
mkdir -p "${MNT}/etc/samba"
{
    echo "# Written by Arch OS. Only what differs from Samba's defaults, see \`testparm -sv\`."
    echo
    echo "[global]"
    echo "   # Hides the version."
    echo "   server string = Samba Server"
    echo
    echo "   # An unknown login becomes the guest, for the public share."
    echo "   map to guest = Bad User"
    echo
    echo "   # The hostname as is through Avahi, not the NetBIOS name in capitals."
    echo "   # https://wiki.archlinux.org/title/Samba"
    echo "   mdns name = mdns"
    echo
    echo "[homes]"
    echo "   comment = Home Directory"
    echo "   read only = no"
    echo "   create mask = 0700"
    echo "   directory mask = 0700"
    echo "   valid users = %S"
    echo
    echo "# Writable by the account only, over the network and locally: anybody could"
    echo "# fill a share every guest may write to."
    echo "[public]"
    echo "   comment = Public Share"
    echo "   path = /srv/samba/public"
    echo "   guest ok = yes"
    echo "   read only = yes"
    echo "   write list = ${ARCH_OS_USERNAME}"
    echo "   force user = ${ARCH_OS_USERNAME}"
    echo "   create mask = 0644"
    echo "   directory mask = 0755"
} >"${MNT}/etc/samba/smb.conf"

# Test samba config
arch-chroot "$MNT" testparm -s /etc/samba/smb.conf

# Create samba public dir
arch-chroot "$MNT" mkdir -p /srv/samba/public
arch-chroot "$MNT" chmod 755 /srv/samba/public
arch-chroot "$MNT" chown "${ARCH_OS_USERNAME}:${ARCH_OS_USERNAME}" /srv/samba/public

# Add user as samba user with same password (different user db)
printf '%s\n%s\n' "$ARCH_OS_PASSWORD" "$ARCH_OS_PASSWORD" |
    arch-chroot "$MNT" smbpasswd -s -a "$ARCH_OS_USERNAME"

# ----------------------------------------------------------------------------

# Set IPv4 only for Windows/WS-Discovery, found faster (appended, the last
# assignment wins)
# https://wiki.archlinux.org/title/Samba#Windows_1709_or_up_does_not_discover_the_samba_server_in_Network_view
{
    echo '# Written by Arch OS.'
    echo 'WSDD_PARAMS="-4"'
} >>"${MNT}/etc/conf.d/wsdd"

# Enable services
arch-chroot "$MNT" systemctl enable smb.service
arch-chroot "$MNT" systemctl enable wsdd.service

# Allow samba in home only, on public Wi-Fi anyone could guess the password (the
# ports of wsdd are open in home anyway)
if [ "$ARCH_OS_FIREWALL_ENABLED" = "true" ]; then
    arch-chroot "$MNT" firewall-offline-cmd --zone=home --add-service=samba
fi
