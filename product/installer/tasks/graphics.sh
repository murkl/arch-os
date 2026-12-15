# https://wiki.archlinux.org/title/Xorg#Driver_installation
# https://wiki.archlinux.org/title/Hardware_video_acceleration

packages=(mesa mesa-utils vulkan-tools)
lib32=(lib32-mesa)
nvidia=false
other=false
cards=0

while IFS=$'\t' read -r vendor device; do
    cards=$((cards + 1))
    case "$vendor" in
    intel)
        other=true
        # iHD decodes from Broadwell on, i965 before it. libva tries iHD first.
        packages+=(vulkan-intel intel-media-driver libva-intel-driver)
        lib32+=(lib32-vulkan-intel)
        ;;
    amd)
        other=true
        packages+=(vulkan-radeon opencl-mesa)
        lib32+=(lib32-vulkan-radeon)
        ;;
    nvidia)
        # The open module drives Turing on, device IDs from 0x1e00. Older cards
        # run on nouveau. https://wiki.archlinux.org/title/NVIDIA#Installation
        if ((device >= 0x1e00)); then
            nvidia=true
        else
            packages+=(vulkan-nouveau)
            lib32+=(lib32-vulkan-nouveau)
        fi
        ;;
    esac
done < <(graphics_cards)

if [ "$nvidia" = "true" ]; then
    # DKMS: prebuilt modules exist for the stock kernel only.
    packages+=(nvidia-open-dkms "${KERNEL}-headers" nvidia-utils nvidia-settings opencl-nvidia libva-nvidia-driver)
    lib32+=(lib32-nvidia-utils)

    # Beside another GPU, prime-run offloads a program to this one.
    # https://wiki.archlinux.org/title/PRIME
    [ "$other" = "true" ] && packages+=(nvidia-prime)
fi

# Two GPUs: GNOME offers to start an app on the other one.
# https://wiki.archlinux.org/title/PRIME#Desktop_environment_integration
[ "$cards" -gt 1 ] && packages+=(switcheroo-control)

# The driver sets modeset and keeps video memory over a suspend by itself. Early
# loading keeps GDM off the firmware's framebuffer. Written before the packages,
# whose hooks then build the images once, after DKMS built the modules.
# https://wiki.archlinux.org/title/NVIDIA#Early_loading
if [ "$nvidia" = "true" ]; then
    mkdir -p "${MNT}/etc/mkinitcpio.conf.d"
    cat >"${MNT}/etc/mkinitcpio.conf.d/30-graphics.conf" <<EOF
# Written by Arch OS.
MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)
EOF

    # NVIDIA alone: the kms hook goes, as the Wiki says, or nouveau lands in the
    # image. Beside another GPU the hook stays for its driver, and nvidia-utils'
    # modprobe.d file, carried in by modconf, blacklists nouveau.
    if [ "$other" != "true" ]; then
        cat >"${MNT}/etc/mkinitcpio.conf.d/31-nvidia-alone.conf" <<'EOF'
# Written by Arch OS. Without the kms hook nouveau stays out of the image.
# https://wiki.archlinux.org/title/NVIDIA#Early_loading
for i in "${!HOOKS[@]}"; do
    [ "${HOOKS[i]}" != kms ] || unset 'HOOKS[i]'
done
EOF
    fi
fi

[ "$ARCH_OS_MULTILIB_ENABLED" = "true" ] && packages+=("${lib32[@]}")
mapfile -t packages < <(printf '%s\n' "${packages[@]}" | sort -u)
chroot_pacman_install "${packages[@]}"
if [ "$cards" -gt 1 ]; then
    arch-chroot "$MNT" systemctl enable switcheroo-control.service
fi
