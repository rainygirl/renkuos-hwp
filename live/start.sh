#!/bin/sh
set -eu
export RENKU_HFT_LIVE=10.0.2.2:8754
exec "$HOME/config/non-packaged/apps/RenkuHWP" "$@"
