##############################################################################
# AUR HELPER | paru
##############################################################################

# Install AUR helper (https://wiki.archlinux.org/title/AUR_helpers)
chroot_aur_install paru

# Create paru config (in the home, password prompts are a personal choice)
paru_dir="$(user_home)/.config/paru"
mkdir -p "$paru_dir"
{
    echo '# Written by Arch OS. paru reads only the first configuration it finds, so this'
    echo '# one includes /etc/paru.conf, as paru.conf(5) suggests.'
    echo
    echo '[options]'
    echo 'Include = /etc/paru.conf'
    echo
    echo '# The newest results last, next to the prompt.'
    echo 'BottomUp'
    echo '# One password for a whole batch of builds, not one per package.'
    echo 'SudoLoop'
} >"${paru_dir}/paru.conf"

# Set correct home permissions
chroot_user_own
