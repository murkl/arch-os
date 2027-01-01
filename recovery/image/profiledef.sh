#!/usr/bin/env bash
# shellcheck disable=SC2034 # Read by mkarchiso

##############################################################################
# ARCH OS RECOVERY | Profile of the Recovery image
##############################################################################

# ISO
iso_name="arch-os-recovery"
iso_version="${ARCH_OS_VERSION:?}"
iso_publisher="Arch OS <https://github.com/murkl/arch-os>"
install_dir="arch"

# PACKAGES
pacman_conf="pacman.conf"

# FILE SYSTEM (without ztailpacking, erofs-utils 1.9.4 wrote ten modules of
# linux 7.2.9 corrupt with it)
airootfs_image_type="erofs"
airootfs_image_tool_options=("-zlzma,109")

# PERMISSIONS
file_permissions=(
    ["/etc/shadow"]="0:0:400"
    ["/opt/arch-os/arch-os"]="0:0:755"
    ["/usr/local/bin/arch-os"]="0:0:755"
    ["/usr/local/bin/arch-os-seed"]="0:0:755"
    ["/usr/local/lib/arch-os/boot-tries.sh"]="0:0:755"
)
