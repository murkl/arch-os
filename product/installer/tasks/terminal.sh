# The gnome task leaves Console out, so only the chosen terminal is installed.
chroot_pacman_install "$ARCH_OS_TERMINAL"

# Either terminal is listed under its generic name, in each language the
# package translates. The copy in /usr/local/share masks the package's entry,
# see the gnome task.
entry="$(arch-chroot "$MNT" pacman -Qlq "$ARCH_OS_TERMINAL" | grep -x '/usr/share/applications/[^/]*\.desktop')"
generic=""
if [ "$ARCH_OS_TERMINAL" = "gnome-console" ]; then
    # Console has no generic name, but its catalog translates Terminal. gettext
    # ignores LANGUAGE in the C locale, and en_US is always generated.
    generic="GenericName=Terminal"
    for mo in "${MNT}"/usr/share/locale/*/LC_MESSAGES/kgx.mo; do
        lang="${mo#"${MNT}/usr/share/locale/"}"
        lang="${lang%%/*}"
        generic+=$'\n'"GenericName[${lang}]=$(arch-chroot "$MNT" env LC_ALL=en_US.UTF-8 LANGUAGE="$lang" \
            gettext -d kgx -c 'shortcut window' Terminal)"
    done
fi
mkdir -p "${MNT}/usr/local/share/applications"
ARCH_OS_GENERIC="$generic" awk '
    function emit(line) {
        if (line ~ /^GenericName(\[|=)/) { print line; sub(/^Generic/, "", line) }
        print line
    }
    BEGIN { print "# Written by Arch OS. Names the app by its generic name."
        n = split(ENVIRON["ARCH_OS_GENERIC"], extra, "\n") }
    /^\[/ { main = $0 == "[Desktop Entry]"; print; if (main) for (i = 1; i <= n; i++) emit(extra[i]); next }
    main && /^(Name|X-GNOME-FullName)(\[|=)/ { next }
    main { emit($0); next }
    { print }' "${MNT}${entry}" >"${MNT}/usr/local/share/applications/${entry##*/}"

# Files offers only Console in its menu. The extension comes only with the AUR
# helper, which keeps it updated.
if [ "$ARCH_OS_TERMINAL" = "ptyxis" ] && [ "$ARCH_OS_AUR_HELPER_ENABLED" = "true" ]; then
    chroot_aur_install nautilus-open-any-terminal
    # No shortcut: with 0.8.2 it opens the folder of the last right-click.
    cat >"${MNT}/etc/dconf/db/local.d/40-arch-os-terminal" <<'CONF'
# Written by Arch OS. A tab in the open Ptyxis window.
[com/github/stunkymonkey/nautilus-open-any-terminal]
terminal='ptyxis'
new-tab=true
use-generic-terminal-name=true
keybindings=''
CONF
    arch-chroot "$MNT" dconf update
fi
