#!/bin/sh
# Exercise the remote installer in a sandbox, without SSH or /Applications.
set -eu
cd "$(dirname "$0")/.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -p "$root/Applications/GitUI.app" "$root/upload" "$root/bin"
touch "$root/Applications/GitUI.app/old" "$root/upload/1.dmg"
sed "s|/Applications/|$root/Applications/|g" scripts/install-upload.sh > "$root/install"
cat > "$root/bin/mock" <<'EOF'
#!/bin/sh
case ${0##*/} in
    codesign) [ "$FAIL" != verify ] ;;
    ditto) mkdir "$2" && touch "$2/new" ;;
    open) [ "$FAIL" != open ] ;;
esac
EOF
chmod +x "$root/bin/mock"
for cmd in hdiutil codesign ditto osascript open; do ln -s mock "$root/bin/$cmd"; done
export PATH="$root/bin:$PATH"
for failure in verify open; do
    if FAIL=$failure sh "$root/install" "$root/upload" 1; then exit 1; fi
    test -f "$root/Applications/GitUI.app/old"
done
FAIL=none sh "$root/install" "$root/upload" 1
test -f "$root/Applications/GitUI.app/new"
