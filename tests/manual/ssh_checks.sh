#!/bin/sh
# Run the real GitUI SSH query from a second Mac with the same architecture.
set -eu
cd "$(dirname "$0")/../.."
client=${1:?Usage: ssh_checks.sh CLIENT ssh://HOST/absolute/path}
repo=${2:?Missing SSH repository URL}
bin=$(cargo test --locked --test github --no-run --message-format=json |
    jq -er 'select(.target.name == "github" and .executable != null) | .executable')

# Pass the URL as data, not part of the remote shell command.
{
    printf '%s\n' "$repo"
    dd if="$bin" bs=65536
} | ssh -T -o BatchMode=yes -o ConnectTimeout=8 -- "$client" '
    set -eu
    IFS= read -r GITUI_TEST_SSH_REPO
    export GITUI_TEST_SSH_REPO
    dir=$(mktemp -d)
    trap '\''rm -f "$dir/github"; rmdir "$dir"'\'' EXIT
    dd of="$dir/github" bs=65536
    chmod 700 "$dir/github"
    "$dir/github" live_ssh_checks --ignored --nocapture
'
