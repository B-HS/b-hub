#!/usr/bin/env bash
# Replaces the running hub. Usage: activate.sh load < image.tar.gz, or activate.sh rollback
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

case "${1:-}" in
    load)
        docker image rm hub:previous > /dev/null 2>&1 || true
        if docker image inspect hub:latest > /dev/null 2>&1; then docker tag hub:latest hub:previous; fi
        gunzip | docker load
        ;;
    rollback)
        docker tag hub:previous hub:latest
        ;;
    *)
        echo 'Usage: activate.sh load|rollback' >&2
        exit 1
        ;;
esac
docker compose up -d
