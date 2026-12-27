#!/bin/sh
# Install the user's private Hanword rendering data separately from the app.
set -eu
src=${1:-"$(dirname "$0")/.build/HFT-개인용"}
dest="$HOME/config/non-packaged/data/fonts/ttfonts"
for name in HGGGT HGGMJ HGJGT; do
    file="$src/$name.rhf"
    if [ ! -f "$file" ] || [ "$(head -c 4 "$file")" != RHF1 ]; then
        echo "개인용 윤곽선 파일을 확인하세요. $file" >&2
        exit 1
    fi
    if [ -e "$dest/$name.rhf" ] && ! cmp -s "$file" "$dest/$name.rhf"; then
        echo "다른 파일이 이미 있습니다. $dest/$name.rhf" >&2
        exit 1
    fi
done
mkdir -p "$dest"
umask 077
for name in HGGGT HGGMJ HGJGT; do
    target="$dest/$name.rhf"
    if [ ! -e "$target" ]; then
        (set -C; cat "$src/$name.rhf" > "$target")
    fi
done
echo "RenkuHWP를 다시 실행하세요."
