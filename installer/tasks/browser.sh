##############################################################################
# BROWSER | Web browser with codecs and language support
##############################################################################

# Each browser runs on Wayland, decodes video on the GPU and keeps its passwords
# in the GNOME keyring. Only what it lacks for this is added.
# https://wiki.archlinux.org/title/Firefox
# https://wiki.archlinux.org/title/Chromium
# https://wiki.archlinux.org/title/Vivaldi

packages=("$ARCH_OS_BROWSER")

# Split locale: de_DE to de and de
locale="${ARCH_OS_LOCALE_LANG%%.*}"
language="${locale%%_*}"
territory=""
[[ $locale == *_* ]] && territory="${locale#*_}"
territory="${territory,,}"

# ----------------------------------------------------------------------------

# Add the first package the repositories hold. None is only logged, any other
# pacman error fails.
packages_add_first() {
    local name out
    for name in "$@"; do
        if out="$(arch-chroot "$MNT" env LC_ALL=C pacman -Sp --print-format %n "$name" 2>&1)"; then
            packages+=("$name")
            return 0
        fi
        if [[ $out != *"target not found"* ]]; then
            log_fail "$out"
            return 1
        fi
    done
    log_info "none of $* is in the repositories for ${locale}"
}

# ----------------------------------------------------------------------------

packages_add_dictionary() {
    packages_add_first "hunspell-${language}_${territory}" "hunspell-${language}" \
        "hunspell-${language}_any"
}

# ----------------------------------------------------------------------------

case "$ARCH_OS_BROWSER" in

"epiphany")
    # Media through GStreamer, spell check through enchant with hunspell
    packages+=(gst-plugins-good gst-plugins-bad gst-libav gst-plugin-va hunspell)
    packages_add_dictionary
    ;;

"firefox")
    # Finds language pack and dictionaries by itself
    packages_add_first "firefox-i18n-${language}-${territory}" "firefox-i18n-${language}"
    packages_add_dictionary
    ;;

"vivaldi")
    # Codecs from the repositories instead of a download into the home
    packages+=(vivaldi-ffmpeg-codecs)
    ;;

esac

# Install packages
chroot_pacman_install "${packages[@]}"

# Set default browser (GLib's own tool, GNOME reads the association)
for type in x-scheme-handler/http x-scheme-handler/https text/html; do
    chroot_user_run gio mime "$type" "$(browser_entry)"
done
