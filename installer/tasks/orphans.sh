##############################################################################
# ORPHANS | Packages no other package needs
##############################################################################

# List orphans (pacman exits 1 for none)
list="$(arch-chroot "$MNT" pacman -Qtdq || allow 1)"
if [ -z "$list" ]; then
    log_info "no orphaned packages"
    return 0
fi

# Remove orphans
mapfile -t orphans <<<"$list"
arch-chroot "$MNT" pacman -Rns --noconfirm "${orphans[@]}"
