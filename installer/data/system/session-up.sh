#!/usr/bin/env bash

##############################################################################
# SESSION UP | Waits for a graphical session on seat0
##############################################################################

# Waits up to $1 seconds for the session of the greeter or of an automatic
# login. Until then the boot does not count as good.
# https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/

# CONFIG
set -u

# ----------------------------------------------------------------------------

# A start to the console, such as one set as default for a repair, brings up no
# session and counts once the disk is mounted
jobs="$(systemctl list-jobs --no-legend graphical.target)"
if [ -z "$jobs" ] && ! systemctl is-active --quiet graphical.target; then
    echo "graphical.target is not part of this start, no session to wait for"
    exit 0
fi

# ----------------------------------------------------------------------------

# Whether the graphical session of user $1 is up
session_up() {
    systemctl --user -M "${1}@" is-active --quiet graphical-session.target 2>/dev/null
}

# Wait for session
deadline=$((SECONDS + $1))
while [ "$SECONDS" -lt "$deadline" ]; do
    user=""
    session="$(loginctl show-seat seat0 -p ActiveSession --value 2>/dev/null)"
    if [ -n "$session" ]; then
        user="$(loginctl show-session "$session" -p Name --value 2>/dev/null)"
    fi
    if [ -n "$user" ] && session_up "$user"; then
        echo "the session of ${user} is up"
        exit 0
    fi
    sleep 2
done

# No session
echo "no session on seat0 was up within $1 s" >&2
loginctl list-sessions --no-pager >&2
exit 1
