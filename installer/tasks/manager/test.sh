has_command system-manager

# Without fakeroot checkupdates fails, and with it the update list. base-devel
# brings it for the build.
has_command fakeroot

if [ "$ARCH_OS_DESKTOP" != "none" ]; then
    # The dock's entry as the session finds it, and its icon in hicolor, the
    # fallback of every theme.
    data="/home/${ARCH_OS_USERNAME}/.local/share"
    [ -z "$(desktop_complaints "${data}/applications/system-manager.desktop")" ]
    found="$(app_listed system-manager.desktop)"
    [ "$found" = true ]
    icon="$(sed -n 's/^Icon=//p' "${MNT}${data}/applications/system-manager.desktop")"
    [ -s "${MNT}${data}/icons/hicolor/scalable/apps/${icon}.svg" ]
fi
