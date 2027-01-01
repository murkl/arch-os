##############################################################################
# PARTITION | Partitions, encryption and btrfs subvolumes
##############################################################################

# Layout and subvolumes: docs/REFERENCE.md
# https://wiki.archlinux.org/title/Installation_guide#Partition_the_disks

# Accounts the packages of an installed Desktop create through sysusers.d,
# beyond those of the live system (kept by hand)
PACKAGE_ACCOUNTS=(_talkd avahi colord cups docker flatpak fwupd gamemode gdm geoclue git)
PACKAGE_ACCOUNTS+=(gnome-remote-desktop malcontent-timer-ext-agent malcontent-timerd)
PACKAGE_ACCOUNTS+=(malcontent-webd nm-openvpn openvpn passim pcscd polkitd rpc rpcuser rtkit)
PACKAGE_ACCOUNTS+=(saned spice-webdavd usbmux vboxsf)

# ////////////////////////////////////////////////////////////////////////////
# VALIDATE
# ////////////////////////////////////////////////////////////////////////////

# Whether the live system or a package claims username $1: useradd would fail
# after the wipe, or the user share the rights of the package
username_reserved() {
    if getent passwd "$1" >/dev/null || getent group "$1" >/dev/null; then
        return 0
    fi
    [[ " ${PACKAGE_ACCOUNTS[*]} " == *" $1 "* ]]
}

# ----------------------------------------------------------------------------

# Check disk (answers from another machine may name any device)
disks="$(options_disks | cut -f1)"
if ! grep -qxF "$ARCH_OS_DISK" <<<"$disks"; then
    log_fail "${ARCH_OS_DISK} is not one of the disks this machine can be installed on"
    exit 10
fi

# Check disk size (a smaller one fills up halfway, with its data already gone)
disk_gib="$CORE_GIB"
[ "$ARCH_OS_DESKTOP_ENABLED" = "false" ] || disk_gib="$DESKTOP_GIB"
if [ "$(lsblk -bdno SIZE "$ARCH_OS_DISK")" -lt $((disk_gib << 30)) ]; then
    log_fail "${ARCH_OS_DISK} holds less than ${disk_gib} GiB"
    exit 12
fi

# Check username (the user is created only after the wipe)
if username_reserved "$ARCH_OS_USERNAME"; then
    log_fail "${ARCH_OS_USERNAME} is claimed by the live system or a package"
    exit 13
fi

# ////////////////////////////////////////////////////////////////////////////
# PREPARE DISK
# ////////////////////////////////////////////////////////////////////////////

boot_part="$(boot_partition "$ARCH_OS_DISK")"
system_part="$(system_partition "$ARCH_OS_DISK")"

# Close what an earlier attempt left mounted or open
swapoff -a || true
sync
unmount_target
if [ -e /dev/mapper/cryptroot ]; then
    cryptsetup close cryptroot
fi

# Check usage (a held partition keeps the kernel from reading the new table).
# lsblk -r joins two mount points of a partition with an escaped newline.
held="$(lsblk -nrpo NAME,TYPE,MOUNTPOINTS "$ARCH_OS_DISK" | awk -F'[ ]' '
    ($2 != "disk" && $2 != "part") || $3 != "" {
        gsub(/\\x0a/, ", ", $3)
        printf "%s %s%s", sep, $1, ($3 == "" ? "" : " at " $3); sep = ";"
    }
')"
if [ -n "$held" ]; then
    log_fail "${ARCH_OS_DISK} is still in use:${held}"
    exit 11
fi

# Get old partitions (only now known, their firmware entries are removed below)
old_parts="$(lsblk -nro PARTUUID "$ARCH_OS_DISK" | awk 'NF { printf "%s ", tolower($1) }')"

# ////////////////////////////////////////////////////////////////////////////
# CREATE PARTITIONS
# ////////////////////////////////////////////////////////////////////////////

# Wipe disk (sgdisk exits 2 on a damaged GPT, which it still wipes)
wipefs -af "$ARCH_OS_DISK"
sgdisk --zap-all "$ARCH_OS_DISK" || allow 2

# Create new GPT partition table
sgdisk -o "$ARCH_OS_DISK"

# Create partition /boot efi partition: 1 GiB
sgdisk --align-end -n 1:0:+1G -t 1:ef00 -c 1:boot "$ARCH_OS_DISK"

# Create partition / (8304 is the type systemd finds the root by) and recovery
# partition (2 MiB more, the backup GPT takes the last sectors)
if [ "$ARCH_OS_RECOVERY_ENABLED" = "true" ]; then
    sgdisk --align-end -n "2:0:-$((RECOVERY_MIB + 2))M" -t 2:8304 -c 2:root "$ARCH_OS_DISK"
    sgdisk -n 3:0:0 -t 3:8300 -c 3:recovery "$ARCH_OS_DISK"
else
    sgdisk --align-end -n 2:0:0 -t 2:8304 -c 2:root "$ARCH_OS_DISK"
fi

# Reload partition table & wait for the device nodes
partprobe "$ARCH_OS_DISK"
udevadm settle

# Wipe old signatures, they survive at the same offsets: mount may read a stale
# LUKS header, and the UUID of the Recovery would be ambiguous
parts=("$boot_part" "$system_part")
if [ "$ARCH_OS_RECOVERY_ENABLED" = "true" ]; then
    parts+=("$(recovery_partition "$ARCH_OS_DISK")")
fi
wipefs -af "${parts[@]}"

# ----------------------------------------------------------------------------

# Remove firmware entries of the wiped partitions (never fatal, a leftover costs
# a menu line)
# https://wiki.archlinux.org/title/Unified_Extensible_Firmware_Interface#efibootmgr
if [ -n "$old_parts" ]; then
    if entries="$(efibootmgr)"; then
        while read -r entry; do
            log_info "removing boot entry ${entry} of a wiped partition"
            efibootmgr -q -b "$entry" -B || log_warn "boot entry ${entry} could not be removed"
        done < <(awk -v parts="$old_parts" '
            BEGIN { n = split(parts, part, " ") }
            /^Boot[0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f][0-9A-Fa-f][* ]/ {
                line = tolower($0)
                for (i = 1; i <= n; i++) {
                    if (index(line, part[i])) { print substr($1, 5, 4); break }
                }
            }
        ' <<<"$entries")
    else
        log_warn "reading the firmware's boot entries failed, old ones stay listed"
    fi
fi

# ////////////////////////////////////////////////////////////////////////////
# ENCRYPTION
# ////////////////////////////////////////////////////////////////////////////

# The passphrase goes through stdin, /proc shows an argument. --persistent keeps
# the options in the header: discards for fstrim, no workqueues on an SSD.
# https://wiki.archlinux.org/title/Dm-crypt/Specialties#Discard/TRIM_support_for_solid_state_drives_(SSD)
# https://wiki.archlinux.org/title/Dm-crypt/Specialties#Disable_workqueue_for_increased_solid_state_drive_(SSD)_performance
root_device="$system_part"
if [ "$ARCH_OS_ENCRYPTION_ENABLED" = "true" ]; then

    # Get passphrase
    passphrase="$ARCH_OS_PASSWORD"
    [ "$ARCH_OS_DISK_PASSWORD_ENABLED" = "true" ] && passphrase="$ARCH_OS_DISK_PASSWORD"

    # Get options
    open_options=(--allow-discards --persistent)
    if [ "$(lsblk -dnro ROTA "$ARCH_OS_DISK")" = "0" ]; then
        open_options+=(--perf-no_read_workqueue --perf-no_write_workqueue)
    fi

    # Encrypt & open
    log_info "encrypting ${system_part}"
    printf '%s' "$passphrase" | cryptsetup -q luksFormat "$system_part"
    printf '%s' "$passphrase" | cryptsetup open "${open_options[@]}" "$system_part" cryptroot
    root_device="/dev/mapper/cryptroot"
fi

# ////////////////////////////////////////////////////////////////////////////
# FORMAT & MOUNT
# ////////////////////////////////////////////////////////////////////////////

# Format disk
mkfs.fat -F 32 -n BOOT "$boot_part"
mkfs.btrfs -f -L BTRFS "$root_device"

# Create subvolumes
mount -v -t btrfs "$root_device" "$MNT"
while read -r subvolume _; do
    btrfs subvolume create "${MNT}/${subvolume}"
done < <(btrfs_subvolumes)
umount -R "$MNT"

# Mount subvolumes (@ first, the others lie inside it)
while IFS=$'\t' read -r subvolume path; do
    mount --mkdir -t btrfs -o "${BTRFS_OPTS},subvol=${subvolume}" \
        "$root_device" "${MNT}${path%/}"
done < <(btrfs_subvolumes)

# Allow everyone to write to /var/tmp, tasks use it before systemd-tmpfiles runs
chmod 1777 "${MNT}/var/tmp"

# Create dirs systemd would create as subvolumes on first boot
mkdir -p "${MNT}/var/lib/portables" "${MNT}/var/lib/machines"

# Mount /boot for root only (genfstab copies the options)
mount -v --mkdir -t vfat -o fmask=0077,dmask=0077 "$boot_part" "${MNT}/boot"
