# https://github.com/murkl/arch-os-manager
chroot_aur_install arch-os-manager

# The menu entry, which `system-manager init` writes into an installed desktop.
if [ "$ARCH_OS_DESKTOP_ENABLED" = "true" ] && ! as_user system-manager init </dev/null; then
    echo "system-manager init failed, its menu entry follows at its first start" >&2
    exit 1
fi
