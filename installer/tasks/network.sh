##############################################################################
# NETWORK | Hostname, NetworkManager and known Wi-Fi networks
##############################################################################

# https://wiki.archlinux.org/title/Installation_guide#Network_configuration

# Set hostname (/etc/hosts stays as shipped, nss-myhostname answers)
echo "$ARCH_OS_HOSTNAME" >"${MNT}/etc/hostname"

# Enable service
arch-chroot "$MNT" systemctl enable NetworkManager

# ----------------------------------------------------------------------------

# Value of key $3 in section $2 of the iwd profile $1
iwd_setting() {
    awk -v section="[$2]" -v key="$3" '
        /^\[/ { inside = ($0 == section); next }
        inside && index($0, key "=") == 1 { print substr($0, length(key) + 2); exit }
    ' "$1"
}

# ----------------------------------------------------------------------------

# Add passphrase $1 to the keyfile on stdin (nmcli takes it on the command line
# only). iwd stores it escaped as GLib reads it.
with_psk() {
    PSK="$1" awk '
        { print }
        $0 == "[wifi-security]" && ENVIRON["PSK"] != "" { print "psk=" ENVIRON["PSK"] }
    '
}

# ----------------------------------------------------------------------------

# Copy every Wi-Fi network the live system joined, the first boot is online
# https://man.archlinux.org/man/iwd.network.5
for profile in /var/lib/iwd/*.psk /var/lib/iwd/*.open; do
    [ -f "$profile" ] || continue
    name="$(basename "$profile")"
    name="${name%.*}"

    # Get SSID (the file name, or = and its hex)
    ssid="$name"
    if [[ $name == =* ]]; then
        hex="${name#=}"
        escaped=""
        while [ -n "$hex" ]; do
            escaped+="\\x${hex:0:2}"
            hex="${hex:2}"
        done
        ssid="$(printf '%b' "$escaped")"
    fi
    args=(type wifi con-name "$ssid" ssid "$ssid")

    # Hidden network
    if [ "$(iwd_setting "$profile" Settings Hidden)" = "true" ]; then
        args+=(wifi.hidden yes)
    fi

    # Passphrase, or the derived key if iwd kept none (wpa-psk covers WPA2 and
    # WPA3 Personal)
    secret=""
    if [[ $profile == *.psk ]]; then
        secret="$(iwd_setting "$profile" Security Passphrase)"
        [ -n "$secret" ] || secret="$(iwd_setting "$profile" Security PreSharedKey)"
        args+=(wifi-sec.key-mgmt wpa-psk)
    fi

    # Create keyfile (a refused profile costs only that network)
    keyfile="${MNT}/etc/NetworkManager/system-connections/${name}.nmconnection"
    if (
        umask 077
        arch-chroot "$MNT" nmcli --offline connection add "${args[@]}" |
            with_psk "$secret" >"$keyfile"
    ); then
        log_info "carried over Wi-Fi ${ssid}"
    else
        rm -f "$keyfile"
        log_warn "Wi-Fi ${ssid} not carried over"
    fi
done
