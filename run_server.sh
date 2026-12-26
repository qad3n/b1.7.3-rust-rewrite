#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

profile="${B173_PROFILE:-release}"
cargo build --profile "$profile" --bin beta173_server
exec "target/$profile/beta173_server" "$@"
