#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
: "${HAIKU_SSH:?Set HAIKU_SSH to an ssh command for the RenkuOS build VM}"
if [[ "${1:-}" != --link-only ]]; then sh native/cross.sh; fi
mkdir -p dist
# Transfer sources and static library to an isolated guest build directory.
remote=$($HAIKU_SSH 'mktemp -d')
[[ $remote =~ ^/tmp/[A-Za-z0-9_.-]+$ ]] || exit 1
COPYFILE_DISABLE=1 tar --no-xattrs -cf - -C "$PWD/native" Editor.cpp EnglishCase.h KeyConvert.h koreanime Advanced.inc AutoText.inc QuickBar.h Characters.h CharacterProfile.h Hanword2022Areas.inc CharacterBlocks.inc ToolButton.h Page.h Objects.h Toolbar.h FormatBar.h Ink.h PageSetup.h BandCanvas.h Folio.h Ruler.h implementation.cc HWP.rdef link.sh -C "$PWD/target/aarch64-unknown-haiku/release" librenkuos_hwp.a |
  $HAIKU_SSH "cd '$remote' && tar xf - && sh link.sh"
$HAIKU_SSH "cat '$remote/RenkuHWP'" > "dist/RenkuHWP.new"
chmod +x 'dist/RenkuHWP.new'
mv 'dist/RenkuHWP.new' 'dist/RenkuHWP'
mkdir -p dist/arm64
cp dist/RenkuHWP dist/arm64/
cp "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/rhwp-0.9.3/{LICENSE,THIRD_PARTY_LICENSES.md} dist/
cp native/timezone.LICENSE dist/
cp native/koreanime/LICENSE dist/koreanime.LICENSE
cp native/hanja.LICENSE native/Unicode.LICENSE native/Hnc.LICENSE native/hnc_data.rs dist/
