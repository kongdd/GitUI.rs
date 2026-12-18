# Only reached when the remote gh has no usable authentication. Never forward a token.
slug=$1 oid=$2 page=$3
socket="$HOME/.config/gitui/ssh-checks/socket"
if [ "$page" = 1 ] && [ -S "$socket" ]; then
    reply=$(printf '%s %s\n' "$slug" "$oid" | /usr/bin/nc -U -w 15 "$socket" 2>/dev/null)
    case "$reply" in
        gitui-ci:*) printf '%s\n' "$reply"; exit ;;
    esac
fi

# Ignore .curlrc and never follow redirects. A partial page must not enter the cache.
get() {
    curl -q -sS --max-time 6 -w '|%{http_code} %header{x-ratelimit-reset}' \
        "https://api.github.com/repos/$slug/commits/$oid/$1?per_page=100&page=$page"
}
fail() {
    # An anonymous 404 cannot distinguish a private repo from a missing commit.
    if [ "${1%% *}" = 404 ] && [ "${reply:-}" = 'error Darwin relay' ]; then
        set -- relay
    fi
    printf 'error %s %s\n' "$(uname -s)" "$1"
    exit
}
# A quota pause must never block authenticated desktop queries.
if [ "${4:-0}" -gt "$(date +%s)" ]; then fail "429 $4"; fi
command -v curl >/dev/null || fail no-curl
check() {
    case "$1" in
        200|200\ *) ;;
        *) fail "$1" ;;
    esac
}
runs=$(get check-runs) || fail network
check "${runs##*|}"
statuses=$(get status) || fail network
check "${statuses##*|}"
printf '%s\n%s\n' "${runs%|*}" "${statuses%|*}"
