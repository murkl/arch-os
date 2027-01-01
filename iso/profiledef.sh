#!/usr/bin/env bash
# shellcheck disable=SC2034 # Read by mkarchiso

##############################################################################
# ARCH OS ISO | Profile of the Installer image
##############################################################################

# ISO
iso_name="arch-os"
iso_version="${ARCH_OS_VERSION:?}"
iso_publisher="Arch OS <https://github.com/murkl/arch-os>"
iso_application="Arch OS ISO"
install_dir="arch"

# LABEL (at most 32 upper case letters, digits and underscores)
iso_label="ARCH_OS_${iso_version//[^[:alnum:]]/_}"
iso_label="${iso_label^^}"
iso_label="${iso_label:0:32}"

# BOOT (UEFI only, the Installer refuses anything else)
bootmodes=("uefi.systemd-boot")

# PACKAGES
pacman_conf="pacman.conf"

# FILE SYSTEM (zstd, xz saves little and costs minutes per build and seconds per
# boot)
airootfs_image_type="squashfs"
airootfs_image_tool_options=("-comp" "zstd" "-Xcompression-level" "19" "-b" "1M")

# PERMISSIONS
file_permissions=(
    ["/etc/shadow"]="0:0:400"
    ["/opt/arch-os/arch-os"]="0:0:755"
    ["/root"]="0:0:750"
    ["/root/.automated_script.sh"]="0:0:755"
    ["/root/.gnupg"]="0:0:700"
    ["/usr/local/bin/arch-os"]="0:0:755"
    ["/usr/local/bin/choose-mirror"]="0:0:755"
    ["/usr/local/bin/livecd-sound"]="0:0:755"
)
