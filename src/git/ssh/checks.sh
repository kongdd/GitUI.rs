# Only reached when the remote gh has no usable authentication. Never forward a token.
slug=$1 oid=$2 page=$3
socket="$HOME/.config/gitui/ssh-checks/socket"
if [ "$page" = approve ]; then
    [ -S "$socket" ] || { echo offline; exit; }
    printf '%s approve\n' "$slug" | /usr/bin/nc -U -w 25 "$socket"
    exit
fi
if [ "$page" = 1 ] && [ -S "$socket" ]; then
    reply=$(printf '%s %s\n' "$slug" "$oid" | /usr/bin/nc -U -w 10 "$socket" 2>/dev/null)
    case "$reply" in gitui-ci:*) printf '%s\n' "$reply"; exit ;; esac
fi

# Ignore .curlrc and never follow redirects. A partial page must not enter the cache.
get() {
    curl -q -sS --max-time 8 -w '|%{http_code}' \
        "https://api.github.com/repos/$slug/commits/$oid/$1?per_page=100&page=$page"
}
fail() {
    printf 'error %s %s\n' "$(uname -s)" "$1"
    exit
}
command -v curl >/dev/null || fail no-curl
runs=$(get check-runs) || fail network
[ "${runs##*|}" = 200 ] || fail "${runs##*|}"
statuses=$(get status) || fail network
[ "${statuses##*|}" = 200 ] || fail "${statuses##*|}"
printf '%s\n%s\n' "${runs%|*}" "${statuses%|*}"
