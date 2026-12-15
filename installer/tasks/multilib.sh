# Before every task that installs lib32 packages.
# https://wiki.archlinux.org/title/Official_repositories#multilib
pacman_include arch-os-multilib.conf <<'EOF'
# Written by Arch OS. Included from /etc/pacman.conf.
[multilib]
Include = /etc/pacman.d/mirrorlist
EOF
chroot_pacman_install -yu
