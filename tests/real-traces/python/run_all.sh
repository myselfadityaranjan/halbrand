#!/bin/sh
# Runs every program in every scenario, three programs at a time, without a network.
WORK=${WORK:-/work}
cd "$(dirname "$0")" || exit 1
python3 -c 'from programs_table import PROGRAMS; print("\n".join(PROGRAMS))' |
  xargs -P 3 -I{} bash sealed.sh python3 run.py {} | tee "$WORK/run_all.log"
