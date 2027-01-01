#!/usr/bin/env bash

##############################################################################
# BOOT TRIES | Gives the boot entries their tries again
##############################################################################

# Written by Arch OS. The entries on the EFI partition $1 get $2 tries, after a
# good start and at every Recovery start. An entry out of tries sorts last, so
# the fallback starts, then the Recovery.
# https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/

# CONFIG
set -eu

# FILES
entries="$1/loader/entries"

# ----------------------------------------------------------------------------

# Nothing to do, a default in loader.conf starts regardless of its tries
if grep -qs '^default' "$1/loader/loader.conf"; then
    exit 0
fi

# Rename entries
for name in main main-fallback; do

    # Find entry, whatever its try count
    found=()
    for file in "${entries}/${name}.conf" "${entries}/${name}+"*.conf; do
        [ ! -e "$file" ] || found+=("$file")
    done
    if [ "${#found[@]}" -eq 0 ]; then
        continue
    fi
    if [ "${#found[@]}" -gt 1 ]; then
        echo "${entries} holds ${name} more than once: ${found[*]}" >&2
        exit 1
    fi

    # Reset tries
    want="${entries}/${name}+$2.conf"
    if [ "${found[0]}" != "$want" ]; then
        mv -f "${found[0]}" "$want"
        echo "renamed ${found[0]##*/} to ${want##*/}"
    fi
done
