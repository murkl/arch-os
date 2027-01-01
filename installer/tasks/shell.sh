home="$(user_home)"
data="$(installer_data)/shell"

packages=(git starship eza bat zoxide fd fzf fastfetch mc btop bash-completion
    zsh zsh-autosuggestions zsh-syntax-highlighting zsh-history-substring-search)

# The prompt's glyphs for a terminal in a window. The console has none,
# see data/shell/bashrc.
[ "$ARCH_OS_DESKTOP" != "none" ] && packages+=(ttf-firacode-nerd)
chroot_pacman_install "${packages[@]}"

# zsh for the account only: root's shell on a broken boot works without zsh and
# its plugins.
for file in aliases bashrc; do
    install -m 644 "${data}/${file}" "${MNT}/root/.${file}"
    install -m 644 "${data}/${file}" "${home}/.${file}"
done
# A login shell reads .bash_profile only, which sources .bashrc. Arch leaves
# root without one.
cp "${MNT}/etc/skel/.bash_profile" "${MNT}/root/.bash_profile"
install -m 644 "${data}/zshrc" "${home}/.zshrc"
for dir in "${MNT}/root" "$home"; do
    install -D -m 644 "${data}/fastfetch.jsonc" "${dir}/.config/fastfetch/config.jsonc"
    install -D -m 644 "${data}/btop.conf" "${dir}/.config/btop/btop.conf"
done
arch-chroot "$MNT" chsh -s /usr/bin/zsh "$ARCH_OS_USERNAME"

# Fetched, so the prompt improves without a release. A preset otherwise.
theme=https://raw.githubusercontent.com/murkl/starship-theme-arch-os/refs/heads/main/starship.toml
if prompt="$(fetch_url --connect-timeout 5 --max-time 30 "$theme")" && [ -n "$prompt" ]; then
    printf '%s\n' "$prompt" >"${home}/.config/starship.toml"
else
    echo "fetching the Arch OS prompt theme failed, using a starship preset"
    arch-chroot "$MNT" /usr/bin/starship preset pure-preset -o "/home/${ARCH_OS_USERNAME}/.config/starship.toml"
fi
cp "${home}/.config/starship.toml" "${MNT}/root/.config/starship.toml"

own_home
