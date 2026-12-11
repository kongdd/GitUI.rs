# All paths are repository-relative; never traverse symlink parents.
case "/$1/" in
    *//*|*/../*|*/./*) echo 'Invalid working tree path.' >&2; exit 1 ;;
esac
path=./$1
parent=${path%/*}
while [ "$parent" != . ]; do
    if [ -L "$parent" ] || { [ -e "$parent" ] && [ ! -d "$parent" ]; }; then
        printf 'Not a directory: %s\n' "$parent" >&2
        exit 1
    fi
    parent=${parent%/*}
done

[ -f "$path" ] && [ ! -L "$path" ] || exit 1
head -c "$2" <"$path"
