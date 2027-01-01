# Never fatal: a machine without Secure Boot still boots. Keys that did not
# enroll end the task with a warning that names the next step.
# docs/REFERENCE.md#secure-boot
# https://wiki.archlinux.org/title/Unified_Extensible_Firmware_Interface/Secure_Boot

# Every file sbctl signs and every EFI binary on the EFI partition, as sbctl
# verify lists them: 1 signed, 0 not, -1 missing. It exits 0 regardless.
boot_chain_signed() {
    local files
    files="$(arch-chroot "$MNT" sbctl verify --json)" || return 1
    if ! jq -e 'length > 0 and all(.[]; .is_signed == 1)' <<<"$files" >/dev/null; then
        echo "sbctl: not every boot file is signed: ${files}" >&2
        return 1
    fi
}

# -s makes sbctl's hook sign the Recovery again on every update. It records no
# file signed already (sbctl 0.18, Sign in sbctl.go), so the boot images rely on
# sbctl's mkinitcpio hook.
if [ -f "${MNT}${RECOVERY_EFI}" ]; then
    arch-chroot "$MNT" sbctl sign -s "$RECOVERY_EFI" || echo "signing the Recovery failed" >&2
fi

# Signed under the .signed name fwupd prefers. Arch ships no shim, so fwupd is
# told to boot without it, and --json drops the progress but keeps the error.
# https://github.com/fwupd/fwupd/blob/main/plugins/uefi-capsule/README.md
updater=/usr/lib/fwupd/efi/fwupdx64.efi
if [ -f "${MNT}${updater}" ]; then
    arch-chroot "$MNT" sbctl sign -s -o "${updater}.signed" "$updater" || echo "signing fwupd's updater failed" >&2
    arch-chroot "$MNT" fwupdtool --json modify-config uefi_capsule DisableShimForSecureBoot true ||
        echo "fwupd still looks for shim, firmware updates need Secure Boot off" >&2
fi

# Checked first, so the log says signed only where it is. Enrolled keys refuse
# whatever is unsigned, possibly at once.
if ! boot_chain_signed; then
    echo "Secure Boot: keys not enrolled, the boot chain is not fully signed" >&2
    exit 1
fi
# Enrolling needs setup mode.
if [ "$(efi_global SetupMode)" != 1 ]; then
    echo "Secure Boot: firmware not in setup mode, keys not enrolled. The boot chain is signed, enrolling later is enough" >&2
    exit 10
fi
# -m keeps Microsoft's certificates, -f the firmware's own, which firmware signed
# by its maker needs. sbctl refuses -f where the firmware's defaults could be
# tampered with, so -m alone follows.
if arch-chroot "$MNT" sbctl enroll-keys -m -f || arch-chroot "$MNT" sbctl enroll-keys -m; then
    echo "Secure Boot: keys enrolled, switch Secure Boot on in the firmware settings"
else
    echo "Secure Boot: enrolling the keys failed" >&2
    exit 10
fi
