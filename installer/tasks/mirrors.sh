##############################################################################
# MIRRORS | Clock, mirror ranking and keyring of the live system
##############################################################################

# Print hardware summary
printf 'machine: %s cores, %s memory, %s on %s, virtualization %s\n' \
    "$(nproc)" \
    "$(awk '/^MemTotal:/ { printf "%.1f GiB", $2 / 1048576 }' /proc/meminfo)" \
    "$(lsblk -bdno SIZE "$ARCH_OS_DISK" | numfmt --to=iec)" \
    "$ARCH_OS_DISK" \
    "$(systemd-detect-virt || allow 1)"

# ----------------------------------------------------------------------------

# Rank the mirrors pacstrap copies into the new system. Never fatal, a slow
# mirror still installs. https://wiki.archlinux.org/title/Reflector
rank_mirrors() {
    local args=(--protocol https --age 12 --latest 10 --sort rate)
    local country ranked_file warnings_file servers unrated

    country="$(mirror_country)"
    [ -n "$country" ] && args+=(--country "$country")
    ranked_file="$(mktemp)"
    warnings_file="$(mktemp)"

    if timeout 120 reflector "${args[@]}" --save "$ranked_file" 2>"$warnings_file" &&
        [ -s "$ranked_file" ]; then

        # reflector exits 0 even if all mirrors timed out, a list worse than the
        # shipped one
        servers="$(grep -c '^Server' "$ranked_file" || allow 1)"
        unrated="$(grep -c 'failed to rate' "$warnings_file" || allow 1)"
        if [ "$servers" -gt "$unrated" ]; then
            install -m 644 "$ranked_file" /etc/pacman.d/mirrorlist
            log_info "installing from ${servers} ranked mirrors"
        else
            log_warn "none of ${servers} mirrors ranked in time, installing from the shipped list"
        fi
    else
        log_warn "ranking mirrors failed, installing from the shipped list"
    fi

    # Print warnings & remove temp files
    cat "$warnings_file" >&2
    rm -f "$ranked_file" "$warnings_file"
}

# ----------------------------------------------------------------------------

# Sync time first, https and the keyring need the right one
# https://wiki.archlinux.org/title/Installation_guide#Update_the_system_clock
timedatectl set-ntp true

# Wait for the keyring of the live system, created after the time sync
if ! timeout 300 systemctl start pacman-init.service; then
    log_fail "no pacman keyring on the live system after 5 minutes"
    exit 10
fi

# Rank mirrors
log_info "ranking mirrors"
rank_mirrors

# Remove the lock of an aborted attempt
pgrep -x pacman >/dev/null || rm -f /var/lib/pacman/db.lck

# Update keyring, a stale one is the most common reason pacman refuses a package
if ! pacman -Sy --noconfirm archlinux-keyring; then
    check_online || exit "$EXIT_OFFLINE"
    log_fail "updating the keyring failed"
    exit 1
fi
