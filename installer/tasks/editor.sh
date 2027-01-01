##############################################################################
# EDITOR | Default text editor with its config
##############################################################################

# Command, also the folder name in data/editor
command="$ARCH_OS_EDITOR"
[ "$command" = "neovim" ] && command="nvim"

# Set default editor (appended, pam_env reads no drop-in)
# https://wiki.archlinux.org/title/Environment_variables
{
    echo "# Written by Arch OS."
    echo "EDITOR=${command}"
    echo "VISUAL=${command}"
} >>"${MNT}/etc/environment"

# Install packages (the syntax highlighting data/editor/nano includes)
if [ "$ARCH_OS_EDITOR" = "nano" ]; then
    chroot_pacman_install nano-syntax-highlighting
fi

# ----------------------------------------------------------------------------

# Copy config for root & user (listed first, a missing folder fails)
editor_dir="$(installer_data)/editor/${command}"
files="$(find "$editor_dir" -type f -printf '%P\n')"
while IFS= read -r file; do
    for home in "${MNT}/root" "$(user_home)"; do
        install -D -m 644 "${editor_dir}/${file}" "${home}/${file}"
    done
done <<<"$files"

# Set correct home permissions
chroot_user_own
