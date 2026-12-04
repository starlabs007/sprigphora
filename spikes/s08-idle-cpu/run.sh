#!/bin/bash
# Run one idle case and cross-check the in-app numbers with `top`
# (no sudo needed for our own process).
#   ./run.sh BIN [args for s08-idle-cpu...]
# Prints the app's RESULT line and one `top` sample over the last 30 s
# of the measurement (CPU %, idle wakeups, energy impact "POWER").
set -u
BIN=$1; shift
WARMUP=10; SECS=60
"$BIN" "$@" --warmup $WARMUP --secs $SECS 2>"${LOG:-/dev/null}" &
PID=$!
sleep $((WARMUP + SECS - 32))
top -l 2 -s 30 -pid $PID -stats pid,cpu,idlew,power | tail -1 | sed 's/^/TOP pid,cpu,idlew,power: /'
wait $PID
