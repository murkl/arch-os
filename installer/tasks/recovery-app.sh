# Besides holding Space at boot. logind lets the local session choose a boot
# entry without a password.

# gjs and libadwaita for the confirmation dialog.
chroot_pacman_install gjs libadwaita

data="$(installer_data)/recovery"
share="${MNT}/usr/local/share"
install -D -m 755 "${data}/arch-os-recovery" "${MNT}/usr/local/bin/arch-os-recovery"
sed -i "s/{{ENTRY}}/$(basename "$RECOVERY_EFI")/" "${MNT}/usr/local/bin/arch-os-recovery"
install -D -m 644 "${data}/arch-os-recovery.desktop" "${share}/applications/arch-os-recovery.desktop"
install -D -m 644 "${data}/arch-os-recovery.svg" "${share}/icons/hicolor/scalable/apps/arch-os-recovery.svg"
install -D -m 644 "${data}/arch-os-recovery-symbolic.svg" "${share}/icons/hicolor/symbolic/apps/arch-os-recovery-symbolic.svg"
