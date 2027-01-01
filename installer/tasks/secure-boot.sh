##############################################################################
# SECURE BOOT | Signatures and firmware keys
##############################################################################

# Never fatal, a machine without Secure Boot still boots
# docs/REFERENCE.md#secure-boot
# https://wiki.archlinux.org/title/Unified_Extensible_Firmware_Interface/Secure_Boot

# Check every file sbctl lists: 1 signed, 0 not, -1 missing (it exits 0 anyway)
boot_chain_signed() {
    local files
    files="$(arch-chroot "$MNT" sbctl verify --json)" || return 1
    if ! jq -e 'length > 0 and all(.[]; .is_signed == 1)' <<<"$files" >/dev/null; then
        log_warn "sbctl: not every boot file is signed: ${files}"
        return 1
    fi
}

# ----------------------------------------------------------------------------

# Sign Recovery (-s repeats it on updates). The boot images rely on sbctl's
# mkinitcpio hook, sbctl sign records no file signed already (sbctl 0.18,
# sbctl.go).
if [ -f "${MNT}${RECOVERY_EFI}" ]; then
    arch-chroot "$MNT" sbctl sign -s "$RECOVERY_EFI" || log_warn "signing the Recovery failed"
fi

# Sign fwupd (it prefers the .signed name) and boot it without shim, which Arch
# does not ship. --json drops the progress but keeps the error.
# https://github.com/fwupd/fwupd/blob/main/plugins/uefi-capsule/README.md
updater="/usr/lib/fwupd/efi/fwupdx64.efi"
if [ -f "${MNT}${updater}" ]; then
    arch-chroot "$MNT" sbctl sign -s -o "${updater}.signed" "$updater" ||
        log_warn "signing fwupd's updater failed"
    arch-chroot "$MNT" fwupdtool --json modify-config uefi_capsule DisableShimForSecureBoot true ||
        log_warn "fwupd still looks for shim, firmware updates need Secure Boot off"
fi

# ----------------------------------------------------------------------------

# Check signatures (enrolled keys refuse unsigned files, possibly at once)
if ! boot_chain_signed; then
    log_fail "Secure Boot: keys not enrolled, the boot chain is not fully signed"
    exit 1
fi

# Check setup mode
if [ "$(efi_global SetupMode)" != 1 ]; then
    log_fail "Secure Boot: firmware not in setup mode, keys not enrolled." \
        "The boot chain is signed, enrolling later is enough"
    exit 10
fi

# Enroll keys with the certificates of Microsoft (-m) and the firmware (-f).
# sbctl refuses -f if the defaults could be tampered with, then -m alone.
if arch-chroot "$MNT" sbctl enroll-keys -m -f || arch-chroot "$MNT" sbctl enroll-keys -m; then
    log_info "Secure Boot: keys enrolled, switch Secure Boot on in the firmware settings"
else
    log_fail "Secure Boot: enrolling the keys failed"
    exit 10
fi
