#!/bin/bash
# Prepares the VPS for the kit apps (Ubuntu or Debian). Safe to run any number of times.
# Deliberately conservative: deletes nothing, does not reset the firewall, does not stop other programs' services, and
# does not turn on a firewall that was off. Runs as root on the VPS (the kit sends it over ssh).
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
say() { echo "[prepare] $*"; }

. /etc/os-release
case "${ID:-}" in
  ubuntu|debian) ;;
  *) echo "ERROR_OS=this kit prepares Ubuntu or Debian; found ${ID:-?} ${VERSION_ID:-?}. Reinstall the VPS with Ubuntu 24.04 through hPanel."; exit 20 ;;
esac

free_gb=$(df -BG / | awk 'NR==2{gsub("G","",$4); print $4}')
if [ "${free_gb:-0}" -lt 6 ]; then echo "ERROR_DISK=only ${free_gb} GB free; the kit needs at least 6 GB."; exit 22; fi

# ports 80 and 443: must be free or already owned by the kit itself
owner_ok=1
for port in 80 443; do
  if ss -ltnH "( sport = :$port )" 2>/dev/null | grep -q .; then
    project=""
    if command -v docker >/dev/null 2>&1; then
      c=$(docker ps --filter "publish=$port" --format '{{.Names}}' 2>/dev/null | head -1)
      [ -n "$c" ] && project=$(docker inspect -f '{{index .Config.Labels "com.docker.compose.project"}}' "$c" 2>/dev/null || true)
    fi
    [ "$project" = "jevkit" ] || owner_ok=0
  fi
done
if [ "$owner_ok" = 0 ]; then
  echo "ERROR_PORTS=ports 80/443 are in use by another program (see the diagnostic)."
  exit 21
fi

say "installing the basics (ca-certificates, curl, tar)"
apt-get update -qq >/dev/null 2>&1 || true
apt-get install -y -qq ca-certificates curl tar gzip >/dev/null

if ! command -v docker >/dev/null 2>&1; then
  say "installing Docker (official get.docker.com script, ~2 min)"
  curl -fsSL https://get.docker.com | sh >/dev/null 2>&1
fi
systemctl enable --now docker >/dev/null 2>&1 || true
if ! docker compose version >/dev/null 2>&1; then
  say "installing the Docker Compose plugin"
  apt-get install -y -qq docker-compose-plugin >/dev/null
fi

# cap for Docker logs (only when no custom configuration exists yet)
if [ ! -f /etc/docker/daemon.json ]; then
  mkdir -p /etc/docker
  echo '{ "log-driver": "json-file", "log-opts": { "max-size": "10m", "max-file": "3" } }' > /etc/docker/daemon.json
  systemctl restart docker
  say "Docker logs limited to 30 MB per container"
fi

# small VPS without swap: app builds can exceed memory
ram_mb=$(awk '/MemTotal/{print int($2/1024)}' /proc/meminfo)
if [ "$ram_mb" -lt 6000 ] && [ "$(swapon --show --noheadings 2>/dev/null | wc -l)" = 0 ] && [ ! -f /swapfile ]; then
  fallocate -l 2G /swapfile && chmod 600 /swapfile && mkswap /swapfile >/dev/null && swapon /swapfile
  grep -q '^/swapfile ' /etc/fstab || echo '/swapfile none swap sw 0 0' >> /etc/fstab
  say "2 GB swap created (/swapfile)"
fi

# system firewall: if ufw is ON, allow 80 and 443 (does not turn it on, reset it, or touch anything else)
if command -v ufw >/dev/null 2>&1 && ufw status 2>/dev/null | grep -q "Status: active"; then
  ufw allow 80/tcp >/dev/null && ufw allow 443/tcp >/dev/null
  say "ufw enabled: ports 80 and 443 allowed"
fi

mkdir -p /etc/jev-kit /opt/jev-kit
chmod 700 /etc/jev-kit
echo "READY=docker $(docker --version | awk '{print $3}' | tr -d ,) · compose $(docker compose version --short) · ${ram_mb} MB RAM · ${free_gb} GB free · $(uname -m)"
