##############################################################################
# SYSTEM | Open the installation and mount it at /mnt
##############################################################################

# Unlock disk & mount its top level
open_target

# ----------------------------------------------------------------------------

# Finish a rollback interrupted between removing the old @ and moving the new
if [ ! -e "${BTRFS_TOP}/@" ] && [ -d "${BTRFS_TOP}/@.new" ]; then
    mv "${BTRFS_TOP}/@.new" "${BTRFS_TOP}/@"
    log_info "finished an interrupted rollback"
fi

# Undo a rollback interrupted earlier (carried subvolumes go back first)
if [ -e "${BTRFS_TOP}/@.new" ]; then
    carry_subvolumes @.new @
    btrfs subvolume delete --recursive "${BTRFS_TOP}/@.new"
    log_info "undid an interrupted rollback"
fi

# ----------------------------------------------------------------------------

# Check subvolumes
present="$(btrfs subvolume list "$BTRFS_TOP" | awk '{ print $NF }')"
missing=()
while read -r subvolume _; do
    grep -qxF "$subvolume" <<<"$present" || missing+=("$subvolume")
done < <(btrfs_subvolumes)
if [ "${#missing[@]}" -gt 0 ]; then
    log_fail "${ARCH_OS_RECOVERY_DISK} lacks ${missing[*]}," \
        "which the Installer of this release creates."
    exit "$EXIT_LAYOUT"
fi

# Mount system
mount_target
log_info "opened ${ARCH_OS_RECOVERY_DISK} at ${MNT}"
