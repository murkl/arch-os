##############################################################################
# MANAGER | Arch OS System Manager
##############################################################################

# Install System Manager (https://github.com/murkl/arch-os-manager)
chroot_aur_install arch-os-manager

# Init manager (creates the menu entry of the desktop)
if [ "$ARCH_OS_DESKTOP_ENABLED" = "true" ]; then
    if ! chroot_user_run system-manager init </dev/null; then
        log_fail "system-manager init failed, its menu entry follows at its first start"
        exit 1
    fi
fi
