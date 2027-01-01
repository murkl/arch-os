##############################################################################
# CONTAINERS | Docker or Podman
##############################################################################

case "$ARCH_OS_CONTAINER_ENGINE" in

"docker") # https://wiki.archlinux.org/title/Docker

    # Create nested subvolumes (images and volumes stay out of snapshots, a
    # rollback keeps them)
    for dir in docker containerd; do
        btrfs subvolume create "${MNT}/var/lib/${dir}" >/dev/null
    done

    # Install packages
    chroot_pacman_install docker docker-buildx docker-compose

    # Bind published ports to localhost, Docker opens them past firewalld
    # https://docs.docker.com/engine/network/packet-filtering-firewalls/
    bind="0.0.0.0"
    [ "$ARCH_OS_FIREWALL_ENABLED" = "true" ] && bind="127.0.0.1"

    # Create docker config (local rotates the logs, json-file never does)
    mkdir -p "${MNT}/etc/docker"
    {
        echo '{'
        echo '    "log-driver": "local",'
        echo '    "ip": "'"${bind}"'",'
        echo '    "default-network-opts": {'
        echo '        "bridge": {'
        echo '            "com.docker.network.bridge.host_binding_ipv4": "'"${bind}"'"'
        echo '        }'
        echo '    }'
        echo '}'
    } >"${MNT}/etc/docker/daemon.json"

    # Enable service (started by the first call, boot does not wait for it). No
    # docker group, it is root without a password.
    arch-chroot "$MNT" systemctl enable docker.socket
    ;;

"podman") # https://wiki.archlinux.org/title/Podman

    # Create nested subvolume (for containers run through sudo)
    btrfs subvolume create "${MNT}/var/lib/containers" >/dev/null

    # Install packages (podman-docker provides docker, podman compose prefers
    # docker-compose)
    chroot_pacman_install podman podman-docker docker-compose

    # Enable service (--global, no session exists yet)
    arch-chroot "$MNT" systemctl --global enable podman.socket

    # Set search registry (Arch sets none, a short name such as nginx prompts)
    mkdir -p "${MNT}/etc/containers/registries.conf.d"
    {
        echo '# Written by Arch OS.'
        echo 'unqualified-search-registries = ["docker.io"]'
    } >"${MNT}/etc/containers/registries.conf.d/10-unqualified-search-registries.conf"

    # Disable notices of the docker and compose wrappers
    touch "${MNT}/etc/containers/nodocker"
    mkdir -p "${MNT}/etc/containers/containers.conf.d"
    {
        echo '# Written by Arch OS.'
        echo '[engine]'
        echo 'compose_warning_logs = false'
    } >"${MNT}/etc/containers/containers.conf.d/10-compose-warning-logs.conf"
    ;;

esac
