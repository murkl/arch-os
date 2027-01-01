##############################################################################
# BOOT | Kernel images, initramfs, boot loader and entries
##############################################################################

# Kind of the boot images, a UKI if the preset of the system builds one
kind="image"
grep -qs '^default_uki=' "${MNT}/etc/mkinitcpio.d/${KERNEL}.preset" && kind="uki"

# ----------------------------------------------------------------------------

# Get kernel command line (a UKI carries its own)
cmdline=""
if [ "$kind" = "image" ]; then

    # From the boot entries, main before fallback, whatever their try count
    entries="${MNT}/boot/loader/entries"
    for entry in "${entries}/main.conf" "${entries}/main+"*.conf \
        "${entries}/main-fallback.conf" "${entries}/main-fallback+"*.conf; do
        [ -e "$entry" ] || continue
        cmdline="$(awk '!found && sub(/^options[[:space:]]+/, "") { print; found = 1 }' "$entry")"
        [ -z "$cmdline" ] || break
    done

    # From the record of the Installer
    if [ -z "$cmdline" ] && [ -s "${MNT}/etc/kernel/cmdline" ]; then
        cmdline="$(<"${MNT}/etc/kernel/cmdline")"
    fi

    if [ -z "$cmdline" ]; then
        log_fail "no boot entry of the system has an options line"
        exit 1
    fi
fi

# ----------------------------------------------------------------------------

# Create mkinitcpio preset (first, it says where the kernels go)
boot_preset "$MNT" "$kind"

# Restore each kernel image from its module folder, where Arch installs it
for dir in "${MNT}/usr/lib/modules/"*/; do
    [ -e "${dir}kernel" ] || continue
    version="$(basename "$dir")"

    # Modules without their image, left by an interrupted removal
    if [ ! -f "${dir}vmlinuz" ] || [ ! -s "${dir}pkgbase" ]; then
        log_fail "No kernel image beside the modules of ${version}."
        exit 10
    fi

    # Replace the old image once the new one is complete
    pkgbase="$(<"${dir}pkgbase")"
    image="${MNT}$(kernel_image "$MNT" "$pkgbase")"
    mkdir -p "$(dirname "$image")"
    cp "${dir}vmlinuz" "${image}.new"
    sync "${image}.new"
    mv -f "${image}.new" "$image"

    # Remove a copy in /boot the preset no longer reads
    [ "$image" = "${MNT}/boot/vmlinuz-${pkgbase}" ] || rm -f "${MNT}/boot/vmlinuz-${pkgbase}"

    # Create module list, left out by an interrupted update
    arch-chroot "$MNT" depmod "$version"
    log_info "restored vmlinuz-${pkgbase} from the modules of ${version}"
done

# Rebuild initial ram disk
[ "$kind" = "image" ] || mkdir -p "${MNT}${UKI_DIR}"
arch-chroot "$MNT" mkinitcpio -P

# ----------------------------------------------------------------------------

# Sign boot images (a moved UKI at its new path, before an entry points at it)
if [ -x "${MNT}/usr/bin/sbctl" ]; then
    if [ "$kind" = "uki" ]; then
        while read -r image; do
            arch-chroot "$MNT" sbctl sign -s "$image"
        done < <(images_of uki)
    fi
    arch-chroot "$MNT" sbctl sign-all ||
        log_warn "signing the boot chain failed." \
            "Enroll or sign by hand before turning Secure Boot back on."
fi

# Install systemd-boot, which a full partition or the firmware may have removed
# (--graceful, a refused firmware entry still starts the fallback path)
bootctl --root="$MNT" --esp-path=/boot --variables=yes --graceful install

# Create boot entries
boot_entries "$MNT" "$kind" "$cmdline"

# ----------------------------------------------------------------------------

# Remove UKIs in EFI/Linux, systemd-boot lists them beside the counted entries
signed="$([ ! -x "${MNT}/usr/bin/sbctl" ] || arch-chroot "$MNT" sbctl list-files --json)"
for old in "/boot/EFI/Linux/arch-${KERNEL}.efi" "/boot/EFI/Linux/arch-${KERNEL}-fallback.efi"; do
    if grep -qF "\"${old}\"" <<<"$signed"; then
        arch-chroot "$MNT" sbctl remove-file "$old"
    fi
    if [ -e "${MNT}${old}" ]; then
        rm -f "${MNT}${old}"
        log_info "removed ${old}, which the entries replace"
    fi
done

clear_loader_default

# Flush to disk, a power cut leaves unwritten files empty on FAT
sync
log_info "boot rebuilt"
