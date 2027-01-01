##############################################################################
# GRAPHICS | Drivers for Intel, AMD and NVIDIA
##############################################################################

# https://wiki.archlinux.org/title/Xorg#Driver_installation
# https://wiki.archlinux.org/title/Hardware_video_acceleration

packages=(mesa mesa-utils vulkan-tools)
lib32=(lib32-mesa)
nvidia="false"
other="false"
cards=0

# Detect graphics cards
while IFS=$'\t' read -r vendor device; do
    cards=$((cards + 1))
    case "$vendor" in

    "intel") # https://wiki.archlinux.org/title/Intel_graphics#Installation
        # intel-media-driver from Broadwell on, libva-intel-driver before it
        other="true"
        packages+=(vulkan-intel intel-media-driver libva-intel-driver)
        lib32+=(lib32-vulkan-intel)
        ;;

    "amd") # https://wiki.archlinux.org/title/AMDGPU#Installation
        other="true"
        packages+=(vulkan-radeon opencl-mesa)
        lib32+=(lib32-vulkan-radeon)
        ;;

    "nvidia") # https://wiki.archlinux.org/title/NVIDIA#Installation
        # nvidia-open from Turing on (device 0x1e00), nouveau before it
        if ((device >= 0x1e00)); then
            nvidia="true"
        else
            packages+=(vulkan-nouveau)
            lib32+=(lib32-vulkan-nouveau)
        fi
        ;;

    esac
done < <(graphics_cards)

# ----------------------------------------------------------------------------

if [ "$nvidia" = "true" ]; then

    # DKMS, prebuilt modules exist for the stock kernel only
    packages+=(nvidia-open-dkms "${KERNEL}-headers")
    packages+=(nvidia-utils nvidia-settings opencl-nvidia libva-nvidia-driver)
    lib32+=(lib32-nvidia-utils)

    # Run a program on this card beside another one (prime-run)
    # https://wiki.archlinux.org/title/PRIME
    [ "$other" = "true" ] && packages+=(nvidia-prime)

    # Load modules early, GDM stays off the firmware's framebuffer. Created
    # before the packages, whose hooks build the images after DKMS.
    # https://wiki.archlinux.org/title/NVIDIA#Early_loading
    mkdir -p "${MNT}/etc/mkinitcpio.conf.d"
    {
        echo '# Written by Arch OS.'
        echo 'MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)'
    } >"${MNT}/etc/mkinitcpio.conf.d/30-graphics.conf"

    # Remove kms hook without another card, it would load nouveau. Beside one it
    # stays, nvidia-utils blacklists nouveau.
    if [ "$other" != "true" ]; then
        # shellcheck disable=SC2016
        {
            echo '# Written by Arch OS. Without the kms hook nouveau stays out of the image.'
            echo '# https://wiki.archlinux.org/title/NVIDIA#Early_loading'
            echo 'for i in "${!HOOKS[@]}"; do'
            echo '    [ "${HOOKS[i]}" != kms ] || unset '\''HOOKS[i]'\'
            echo 'done'
        } >"${MNT}/etc/mkinitcpio.conf.d/31-nvidia-alone.conf"
    fi
fi

# ----------------------------------------------------------------------------

# Start an app on the other card from GNOME
# https://wiki.archlinux.org/title/PRIME#Desktop_environment_integration
[ "$cards" -gt 1 ] && packages+=(switcheroo-control)

# Add 32-bit packages
[ "$ARCH_OS_MULTILIB_ENABLED" = "true" ] && packages+=("${lib32[@]}")

# Install packages (sorted, two cards may name the same one)
mapfile -t packages < <(printf '%s\n' "${packages[@]}" | sort -u)
chroot_pacman_install "${packages[@]}"

# Enable service
if [ "$cards" -gt 1 ]; then
    arch-chroot "$MNT" systemctl enable switcheroo-control.service
fi
