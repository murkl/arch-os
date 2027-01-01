# No plugins, so the package is all there is to update.

# The command, also the name of its folder in data/editor/.
command="$ARCH_OS_EDITOR"
[ "$command" = "neovim" ] && command=nvim

# sudoedit, git and systemctl edit fall back on vi, which base lacks. Appended,
# since pam_env reads no drop-in.
# https://wiki.archlinux.org/title/Environment_variables
cat >>"${MNT}/etc/environment" <<EOF
# Written by Arch OS.
EDITOR=${command}
VISUAL=${command}
EOF

# nano's own highlighting covers few languages. data/editor/nano includes this
# set.
if [ "$ARCH_OS_EDITOR" = "nano" ]; then
    chroot_pacman_install nano-syntax-highlighting
fi

# data/editor/<command>/ mirrors a home and lands in root's and the account's,
# not in /etc, which the package owns. Listed first, so a missing folder fails.
src="$(installer_data)/editor/${command}"
files="$(find "$src" -type f -printf '%P\n')"
while IFS= read -r file; do
    for home in "${MNT}/root" "$(user_home)"; do
        install -D -m 644 "${src}/${file}" "${home}/${file}"
    done
done <<<"$files"

own_home
