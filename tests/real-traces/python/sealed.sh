#!/bin/bash
# Runs a command without any network but the machine's own loopback, so that no question
# and no telemetry can leave: sh sealed.sh python3 run.py single
exec sudo unshare --net bash -c 'ip link set lo up && exec setpriv --reuid "$0" --regid "$1" --clear-groups env HOME=/tmp WORK="$2" "${@:3}"' \
  "$(id -u)" "$(id -g)" "${WORK:-/work}" "$@"
