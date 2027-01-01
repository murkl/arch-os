#!/usr/bin/env bash

##############################################################################
# BOOT SNAPSHOT | One snapshot of the system as it last started well
##############################################################################

# It has no cleanup algorithm, the limit for the snapshots around package
# transactions leaves it alone.

# CONFIG
set -euo pipefail

# SNAPSHOT
MARK="arch-os=boot"

# ----------------------------------------------------------------------------

# Create new snapshot first, a failed one leaves the one before
new="$(snapper -c root create --print-number \
    --description "last good boot" --userdata "$MARK")"

# Get old snapshots
list="$(snapper -c root --csvout --no-headers list --columns number,userdata)"
old=()
while IFS=, read -r number userdata; do
    if [ "$userdata" = "$MARK" ] && [ "$number" != "$new" ]; then
        old+=("$number")
    fi
done <<<"$list"

# Remove old snapshots
[ "${#old[@]}" -eq 0 ] || snapper -c root delete "${old[@]}"
echo "snapshot ${new} holds this start"
