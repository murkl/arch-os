# Opens the installation and mounts it at /mnt as it mounts itself.

open_target

# A rollback interrupted between removing the old @ and moving in the new one.
if [ ! -e "${BTRFS_TOP}/@" ] && [ -d "${BTRFS_TOP}/@.new" ]; then
    mv "${BTRFS_TOP}/@.new" "${BTRFS_TOP}/@"
    echo "finished an interrupted rollback"
fi

# One interrupted earlier, with the old @ still in place: the subvolumes it
# carried go back before its new @ goes.
if [ -e "${BTRFS_TOP}/@.new" ]; then
    carry_subvolumes @.new @
    btrfs subvolume delete --recursive "${BTRFS_TOP}/@.new"
    echo "undid an interrupted rollback"
fi

present="$(btrfs subvolume list "$BTRFS_TOP" | awk '{ print $NF }')"
missing=()
while read -r subvolume _; do
    grep -qxF "$subvolume" <<<"$present" || missing+=("$subvolume")
done < <(btrfs_subvolumes)
if [ "${#missing[@]}" -gt 0 ]; then
    echo "${ARCH_OS_RECOVERY_DISK} lacks ${missing[*]}, which the Installer of this release creates." >&2
    exit "$EXIT_LAYOUT"
fi
mount_target

echo "opened ${ARCH_OS_RECOVERY_DISK} at ${MNT}"
