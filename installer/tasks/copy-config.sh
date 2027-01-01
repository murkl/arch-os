##############################################################################
# COPY CONFIG | Answers and log of the installation
##############################################################################

# Create log dir
log_dir="${MNT}/var/log/arch-os"
install -d -m 755 "$log_dir"

# Copy answers (they hold no password)
install -m 600 "$MODULE_CONF" "${log_dir}/installer.conf"

# Copy log with the result (written directly, output reaches the log only after
# the copy)
echo "$(date '+%Y-%m-%d %H:%M:%S') INFO  Arch OS installed" >>"$MODULE_LOG"
install -m 600 "$MODULE_LOG" "${log_dir}/installer.log"

# Flush to disk, a power cut would leave empty boot files on the EFI partition
sync
