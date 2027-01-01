##############################################################################
# VM GUEST | Tools of the detected hypervisor
##############################################################################

hypervisor="$(systemd-detect-virt || allow 1)"

case "$hypervisor" in

"kvm" | "qemu") # Services are static and started by udev
    log_info "detected QEMU"
    packages=(qemu-guest-agent)

    # Clipboard, screen size & shared folders of GNOME Boxes
    [ "$ARCH_OS_DESKTOP_ENABLED" = "true" ] && packages+=(spice-vdagent phodav)

    chroot_pacman_install "${packages[@]}"
    ;;

"vmware")
    log_info "detected VMware"
    chroot_pacman_install open-vm-tools
    arch-chroot "$MNT" systemctl enable vmtoolsd
    arch-chroot "$MNT" systemctl enable vmware-vmblock-fuse
    ;;

"oracle")
    log_info "detected VirtualBox"
    if [ "$ARCH_OS_DESKTOP_ENABLED" = "true" ]; then
        chroot_pacman_install virtualbox-guest-utils
    else
        chroot_pacman_install virtualbox-guest-utils-nox # Without X11
    fi
    arch-chroot "$MNT" systemctl enable vboxservice

    # Add user to vboxsf group (shared folders)
    arch-chroot "$MNT" usermod -aG vboxsf "$ARCH_OS_USERNAME"
    ;;

"microsoft") # No file copy, hv_fcopy_uio_daemon ships no unit
    log_info "detected Hyper-V"
    chroot_pacman_install hyperv
    arch-chroot "$MNT" systemctl enable hv_kvp_daemon
    arch-chroot "$MNT" systemctl enable hv_vss_daemon
    ;;

*)
    log_info "detected ${hypervisor}, no guest tools"
    ;;

esac
