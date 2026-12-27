#!/bin/sh
set -eu
cd "$(dirname "$0")"
if ! command -v koreanime-setup >/dev/null; then
    echo '한국어 입력은 pkgman install koreanime 로 설치할 수 있습니다.'
fi
apps="$HOME/config/non-packaged/apps"
menu="$HOME/config/settings/deskbar/menu/Applications"
faces="$HOME/config/non-packaged/data/fonts/ttfonts"
mkdir -p "$apps" "$menu" "$faces"
if [ -d fonts/hcr ]; then
    (cd fonts/hcr; sha256sum -c ../HCR.sha256)
    cp fonts/HCR.md "$faces/RenkuHWP-HCR.md"
fi
for face in fonts/RenkuHanja.ttf fonts/NotoEmoji.ttf fonts/NanumMyeongjo-*.ttf fonts/hcr/HANBatang*.ttf fonts/hcr/HANDotum*.ttf; do
    [ -f "$face" ] || continue
    target="$faces/${face##*/}"
    if [ ! -e "$target" ]; then cp "$face" "$target"; fi
done
cp fonts/Hanazono.LICENSE "$faces/RenkuHWP-Hanazono.LICENSE"
cp fonts/NotoEmoji-OFL.txt "$faces/RenkuHWP-NotoEmoji-OFL.txt"
cp fonts/OFL.txt "$faces/RenkuHWP-NanumMyeongjo-OFL.txt"
cp 'dist/RenkuHWP' "$apps/RenkuHWP.new"
chmod +x "$apps/RenkuHWP.new"
mv "$apps/RenkuHWP.new" "$apps/RenkuHWP"
ln -sf "$apps/RenkuHWP" "$menu/RenkuHWP"
# Only retire the shortcut created by our old installer.
old="$menu/RenkuOS HWP"
if [ -L "$old" ] && [ "$(readlink "$old")" = "$apps/RenkuOS HWP" ]; then
    unlink "$old"
fi
echo "$apps/RenkuHWP"
