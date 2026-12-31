# Before the package, so the entry works too when it is installed later.
cat >"${MNT}/etc/dconf/db/local.d/40-arch-os-terminal" <<'EOF'
# Written by Arch OS. A tab in the open Ptyxis window.
[com/github/stunkymonkey/nautilus-open-any-terminal]
terminal='ptyxis'
new-tab=true
use-generic-terminal-name=true
EOF
arch-chroot "$MNT" dconf update

# https://github.com/Stunkymonkey/nautilus-open-any-terminal
chroot_aur_install nautilus-open-any-terminal
