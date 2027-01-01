##############################################################################
# RECOVERY APP | Restart into the Recovery from the desktop
##############################################################################

# logind lets the local session choose a boot entry without a password

# Install packages (confirmation dialog)
chroot_pacman_install gjs libadwaita

# Create app
recovery_data="$(installer_data)/recovery"
app="${MNT}/usr/local/bin/arch-os-recovery"
install -D -m 755 "${recovery_data}/arch-os-recovery" "$app"
sed -i "s/{{ENTRY}}/$(basename "$RECOVERY_EFI")/" "$app"

# Create desktop entry
install -D -m 644 "${recovery_data}/arch-os-recovery.desktop" \
    "${MNT}/usr/local/share/applications/arch-os-recovery.desktop"

# Create icons
icons="${MNT}/usr/local/share/icons/hicolor"
install -D -m 644 "${recovery_data}/arch-os-recovery.svg" \
    "${icons}/scalable/apps/arch-os-recovery.svg"
install -D -m 644 "${recovery_data}/arch-os-recovery-symbolic.svg" \
    "${icons}/symbolic/apps/arch-os-recovery-symbolic.svg"
