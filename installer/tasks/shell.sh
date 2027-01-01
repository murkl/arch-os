##############################################################################
# SHELL | zsh, prompt and command line tools
##############################################################################

home="$(user_home)"
shell_data="$(installer_data)/shell"

# Install packages
packages=(git starship eza bat zoxide fd fzf fastfetch mc btop bash-completion)
packages+=(zsh zsh-autosuggestions zsh-syntax-highlighting zsh-history-substring-search)
chroot_pacman_install "${packages[@]}"

# ----------------------------------------------------------------------------

# Create aliases & bash config for root & user
for file in aliases bashrc; do
    install -m 644 "${shell_data}/${file}" "${MNT}/root/.${file}"
    install -m 644 "${shell_data}/${file}" "${home}/.${file}"
done

# Create bash profile for root, which sources .bashrc (Arch ships none)
cp "${MNT}/etc/skel/.bash_profile" "${MNT}/root/.bash_profile"

# Create zsh config for user (root's shell must work on a broken system)
install -m 644 "${shell_data}/zshrc" "${home}/.zshrc"

# Create fastfetch & btop config for root & user
for dir in "${MNT}/root" "$home"; do
    install -D -m 644 "${shell_data}/fastfetch.jsonc" "${dir}/.config/fastfetch/config.jsonc"
    install -D -m 644 "${shell_data}/btop.conf" "${dir}/.config/btop/btop.conf"
done

# Set zsh for user
arch-chroot "$MNT" chsh -s /usr/bin/zsh "$ARCH_OS_USERNAME"

# ----------------------------------------------------------------------------

# Download Arch OS starship theme (improves without a release)
theme="${home}/.config/starship.toml"
theme_url="https://raw.githubusercontent.com/murkl/starship-theme-arch-os/refs/heads/main/starship.toml"
if prompt="$(fetch_url --connect-timeout 5 --max-time 30 "$theme_url")" && [ -n "$prompt" ]; then
    printf '%s\n' "$prompt" >"$theme"
else
    # Theme fallback
    log_info "fetching the Arch OS prompt theme failed, using a starship preset"
    arch-chroot "$MNT" /usr/bin/starship preset pure-preset \
        -o "/home/${ARCH_OS_USERNAME}/.config/starship.toml"
fi
cp "$theme" "${MNT}/root/.config/starship.toml"

# Set correct home permissions
chroot_user_own
