##############################################################################
# SNAPSHOT | Roll back @ to the chosen snapshot
##############################################################################

# The new @ is built before the old one is touched, an interrupted rollback
# leaves the system as it was
# https://wiki.archlinux.org/title/Btrfs#Restoring_a_snapshot

# Check snapshot
snapshot="@snapshots/${ARCH_OS_RECOVERY_SNAPSHOT}/snapshot"
if [ ! -d "${BTRFS_TOP}/${snapshot}" ]; then
    log_fail "No snapshot at ${snapshot}."
    return 1
fi

# ----------------------------------------------------------------------------

# Keep the replaced system read-only under the next number, as snapper rollback
# does, the rollback can be undone from the same list
keep_replaced() {
    local number=0
    local dir snapshot_dir

    # Get next number
    for dir in "${BTRFS_TOP}/@snapshots/"*/; do
        dir="$(basename "$dir")"
        if [[ $dir =~ ^[0-9]+$ ]] && [ "$dir" -gt "$number" ]; then
            number="$dir"
        fi
    done
    number=$((number + 1))

    # Create snapshot
    snapshot_dir="${BTRFS_TOP}/@snapshots/${number}"
    mkdir "$snapshot_dir"
    btrfs subvolume snapshot -r "${BTRFS_TOP}/@" "${snapshot_dir}/snapshot"
    {
        echo '<?xml version="1.0"?>'
        echo '<snapshot>'
        echo '  <type>single</type>'
        echo "  <num>${number}</num>"
        echo "  <date>$(date -u '+%F %T')</date>"
        echo '  <description>rollback backup</description>'
        echo '  <cleanup>number</cleanup>'
        echo '</snapshot>'
    } >"${snapshot_dir}/info.xml"
    chmod 640 "${snapshot_dir}/info.xml"

    log_info "kept the replaced system as snapshot ${number}"
}

# ----------------------------------------------------------------------------

# Unmount system, a mounted @ cannot be replaced
unmount_target

# Create new @
btrfs subvolume snapshot "${BTRFS_TOP}/${snapshot}" "${BTRFS_TOP}/@.new"

# Copy Secure Boot keys, they belong to the firmware and an older snapshot could
# sign nothing
if [ -d "${BTRFS_TOP}/@/var/lib/sbctl" ]; then
    rm -rf "${BTRFS_TOP}/@.new/var/lib/sbctl"
    cp -a "${BTRFS_TOP}/@/var/lib/sbctl" "${BTRFS_TOP}/@.new/var/lib/sbctl"
fi

# Replace @
keep_replaced
carry_subvolumes @ @.new
btrfs subvolume delete --recursive "${BTRFS_TOP}/@"
mv "${BTRFS_TOP}/@.new" "${BTRFS_TOP}/@"
mount_target

# ----------------------------------------------------------------------------

# Remove files the snapshot lacks from sbctl's list, one fails every signing
signed_files="${MNT}/var/lib/sbctl/files.json"
if [ -s "$signed_files" ]; then
    while IFS= read -r file; do
        arch-chroot "$MNT" test -e "$file" || arch-chroot "$MNT" sbctl remove-file "$file"
    done < <(jq -r 'keys[]' "$signed_files")
fi

# Remove the lock of the transaction that broke the system
rm -f "${MNT}/var/lib/pacman/db.lck"

# Flush to disk, btrfs commits the swap only on its next transaction
sync
log_info "@ is now ${snapshot}"
