# Puts the snapshot in place of @. The new @ is built before the old one is
# touched, so an interrupted rollback leaves the system as it was.
# https://wiki.archlinux.org/title/Btrfs#Restoring_a_snapshot

snapshot="@snapshots/${ARCH_OS_RECOVERY_SNAPSHOT}/snapshot"
if [ ! -d "${BTRFS_TOP}/${snapshot}" ]; then
    echo "No snapshot at ${snapshot}." >&2
    return 1
fi

# Keeps the replaced system read-only under the next number, as snapper
# rollback does, so the rollback can be undone from the same list.
keep_replaced() {
    local dir number=0
    for dir in "${BTRFS_TOP}/@snapshots/"*/; do
        dir="$(basename "$dir")"
        if [[ $dir =~ ^[0-9]+$ ]] && [ "$dir" -gt "$number" ]; then
            number="$dir"
        fi
    done
    number=$((number + 1))
    mkdir "${BTRFS_TOP}/@snapshots/${number}"
    btrfs subvolume snapshot -r "${BTRFS_TOP}/@" "${BTRFS_TOP}/@snapshots/${number}/snapshot"
    cat >"${BTRFS_TOP}/@snapshots/${number}/info.xml" <<EOF
<?xml version="1.0"?>
<snapshot>
  <type>single</type>
  <num>${number}</num>
  <date>$(date -u '+%F %T')</date>
  <description>rollback backup</description>
  <cleanup>number</cleanup>
</snapshot>
EOF
    chmod 640 "${BTRFS_TOP}/@snapshots/${number}/info.xml"
    echo "kept the replaced system as snapshot ${number}"
}

# @ cannot be replaced while mounted.
unmount_target

btrfs subvolume snapshot "${BTRFS_TOP}/${snapshot}" "${BTRFS_TOP}/@.new"

# The Secure Boot keys belong to the firmware, not to a snapshot. An older
# snapshot could sign nothing it rebuilds.
if [ -d "${BTRFS_TOP}/@/var/lib/sbctl" ]; then
    rm -rf "${BTRFS_TOP}/@.new/var/lib/sbctl"
    cp -a "${BTRFS_TOP}/@/var/lib/sbctl" "${BTRFS_TOP}/@.new/var/lib/sbctl"
fi

keep_replaced
carry_subvolumes @ @.new
btrfs subvolume delete --recursive "${BTRFS_TOP}/@"
mv "${BTRFS_TOP}/@.new" "${BTRFS_TOP}/@"
mount_target

# sbctl's list of files to sign came with the keys. An entry for a file the
# snapshot lacks, such as an updater installed later, fails every signing.
signed="${MNT}/var/lib/sbctl/files.json"
if [ -s "$signed" ]; then
    while IFS= read -r file; do
        arch-chroot "$MNT" test -e "$file" || arch-chroot "$MNT" sbctl remove-file "$file"
    done < <(jq -r 'keys[]' "$signed")
fi

# A lock left by the breaking transaction would block further repairs.
rm -f "${MNT}/var/lib/pacman/db.lck"

# On disk before reporting: btrfs commits this swap only on its next
# transaction.
sync
echo "@ is now ${snapshot}"
