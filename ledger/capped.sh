#!/bin/sh
# Runs a command that can't take more than 8 GB of memory, so it can't starve the rest of the machine.
# usage: capped.sh COMMAND...
exec systemd-run --user --scope --quiet -p MemoryMax="${CAP:-8G}" -p MemorySwapMax=0 -- "$@"
