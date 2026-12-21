#!/bin/bash
# VPS diagnostic, read-only: system, memory, disk, Docker, who uses ports 80/443, and the firewall.
# The kit sends this script over ssh and reads the KEY=value lines.
set -u
. /etc/os-release 2>/dev/null || true
echo "OS=${ID:-?} ${VERSION_ID:-?}"
echo "ARCH=$(uname -m)"
echo "RAM_MB=$(awk '/MemTotal/{print int($2/1024)}' /proc/meminfo)"
echo "RAM_FREE_MB=$(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo)"
echo "SWAP_MB=$(awk '/SwapTotal/{print int($2/1024)}' /proc/meminfo)"
echo "DISK_FREE_GB=$(df -BG / | awk 'NR==2{gsub("G","",$4); print $4}')"
echo "CPUS=$(nproc)"
if command -v docker >/dev/null 2>&1; then
  echo "DOCKER=$(docker --version 2>/dev/null | awk '{print $3}' | tr -d ,)"
  echo "COMPOSE=$(docker compose version --short 2>/dev/null || echo no)"
  echo "KIT_RUNNING=$(docker ps --filter label=com.docker.compose.project=jevkit -q 2>/dev/null | wc -l | tr -d ' ')"
  for port in 80 443; do
    for c in $(docker ps --filter "publish=$port" --format '{{.Names}}' 2>/dev/null); do
      project=$(docker inspect -f '{{index .Config.Labels "com.docker.compose.project"}}' "$c" 2>/dev/null)
      echo "PORT_${port}_CONTAINER=$c project=${project:-none}"
    done
  done
else
  echo "DOCKER=no"
fi
for port in 80 443; do
  line=$(ss -ltnpH "( sport = :$port )" 2>/dev/null | head -1)
  if [ -n "$line" ]; then
    prog=$(echo "$line" | sed -n 's/.*users:(("\\([^"]*\\)".*/\\1/p')
    echo "PORT_${port}=${prog:-busy}"
  else
    echo "PORT_${port}=free"
  fi
done
if command -v ufw >/dev/null 2>&1; then echo "UFW=$(ufw status 2>/dev/null | head -1 | awk '{print $2}')"; else echo "UFW=missing"; fi
echo "SSH_PORT=${SSH_CONNECTION##* }"
echo "DONE=ok"
