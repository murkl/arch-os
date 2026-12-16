# The backup target is asked at its first start.
chroot_pacman_install "$ARCH_OS_BACKUP"

# Pika is listed under its generic name, in each language the package
# translates. The copy in /usr/local/share masks the package's entry, see the
# gnome task.
if [ "$ARCH_OS_BACKUP" = "pika-backup" ]; then
    entry=org.gnome.World.PikaBackup.desktop
    mkdir -p "${MNT}/usr/local/share/applications"
    awk 'BEGIN { print "# Written by Arch OS. Names the app by its generic name." }
        /^\[/ { main = $0 == "[Desktop Entry]" }
        main && /^(Name|X-GNOME-FullName)(\[|=)/ { next }
        main && /^GenericName(\[|=)/ { print; sub(/^Generic/, "") }
        { print }' "${MNT}/usr/share/applications/${entry}" >"${MNT}/usr/local/share/applications/${entry}"
fi
