# https://wiki.archlinux.org/title/AUR_helpers
chroot_aur_install paru

# In the account's home, since password prompts are a personal choice.
config="$(user_home)/.config/paru"
mkdir -p "$config"
cat >"${config}/paru.conf" <<'EOF'
# Written by Arch OS. paru reads only the first configuration it finds, so this
# one includes /etc/paru.conf, as paru.conf(5) suggests.

[options]
Include = /etc/paru.conf

# The newest results last, next to the prompt.
BottomUp
# One password for a whole batch of builds, not one per package.
SudoLoop
EOF
own_home
