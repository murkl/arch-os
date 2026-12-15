# wsdd, so Windows finds the machine.
# https://wiki.archlinux.org/title/Samba

chroot_pacman_install samba wsdd

mkdir -p "${MNT}/etc/samba"
cat >"${MNT}/etc/samba/smb.conf" <<EOF
# Written by Arch OS. Only what differs from Samba's defaults, see \`testparm -sv\`.

[global]
   # Hides the version.
   server string = Samba Server

   # An unknown login becomes the guest, for the public share.
   map to guest = Bad User

   # The hostname as is through Avahi, not the NetBIOS name in capitals.
   # https://wiki.archlinux.org/title/Samba
   mdns name = mdns

[homes]
   comment = Home Directory
   read only = no
   create mask = 0700
   directory mask = 0700
   valid users = %S

# Writable by the account only, over the network and locally: anybody could
# fill a share every guest may write to.
[public]
   comment = Public Share
   path = /srv/samba/public
   guest ok = yes
   read only = yes
   write list = ${ARCH_OS_USERNAME}
   force user = ${ARCH_OS_USERNAME}
   create mask = 0644
   directory mask = 0755
EOF
arch-chroot "$MNT" testparm -s /etc/samba/smb.conf

arch-chroot "$MNT" mkdir -p /srv/samba/public
arch-chroot "$MNT" chmod 755 /srv/samba/public
arch-chroot "$MNT" chown "${ARCH_OS_USERNAME}:${ARCH_OS_USERNAME}" /srv/samba/public

# Samba keeps its own password database, set to the account's password.
printf '%s\n%s\n' "$ARCH_OS_PASSWORD" "$ARCH_OS_PASSWORD" | arch-chroot "$MNT" smbpasswd -s -a "$ARCH_OS_USERNAME"

# IPv4 only, which Windows finds faster. Appended to the unit's environment
# file, whose last assignment wins over the shipped `--workgroup WORKGROUP`,
# wsdd's default anyway.
# https://wiki.archlinux.org/title/Samba#Windows_1709_or_up_does_not_discover_the_samba_server_in_Network_view
cat >>"${MNT}/etc/conf.d/wsdd" <<'EOF'
# Written by Arch OS.
WSDD_PARAMS="-4"
EOF

arch-chroot "$MNT" systemctl enable smb.service
arch-chroot "$MNT" systemctl enable wsdd.service

# home only: on public Wi-Fi anybody there can guess the share's password.
# wsdd's ports lie in the range home opens anyway.
if [ "$ARCH_OS_FIREWALL_ENABLED" = "true" ]; then
    arch-chroot "$MNT" firewall-offline-cmd --zone=home --add-service=samba
fi
