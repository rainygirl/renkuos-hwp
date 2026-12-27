#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
arch=$1
case $arch in
 x86) ct=vaio-p-builder; target=i686;;
 x86_64) ct=haiku-chromium;target=x86_64;;
 *) exit 2;;
esac
d=/tmp/renkuhwp-$arch-$$
docker exec "$ct" mkdir -p "$d"
trap 'docker exec "$ct" rm -rf "$d"' EXIT
COPYFILE_DISABLE=1 tar --no-xattrs -cf - -C native . | docker exec -i "$ct" tar xf - -C "$d"
docker exec -i -w "$d" "$ct" bash -s "$arch" <<'BUILD'
set -eu
if [ "$1" = x86 ]; then
 G=/vaio-p/work/generated.x86_gcc2h
 P=$G/objects/haiku/x86_gcc2/packaging/packages_build/regular
 export LD_LIBRARY_PATH=$G/objects/linux/lib
 mkdir syslibs
 for pkg in gcc_x86_syslibs_devel gcc_x86_syslibs; do
  $(ls -d $G/objects/linux/*/release/tools | head -1)/package/package extract -C syslibs $(ls $G/download/$pkg-*.hpkg|head -1)
 done
 S=$PWD/sysroot/boot/system
 mkdir -p "$S/develop/lib"
 ln -s "$P/hpkg_-haiku_devel.hpkg/contents/develop/headers" "$S/develop/headers"
 dev=$P/hpkg_-haiku_x86_devel.hpkg/contents/develop
 cp -a "$dev/lib/x86" "$S/develop/lib/"
 ln -s "$P/hpkg_-haiku_x86.hpkg/contents/lib" "$S/lib"
 CXX="$G/cross-tools-x86/bin/i586-pc-haiku-g++ --sysroot=$PWD/sysroot -I$dev/headers"
 LIB="-B$S/develop/lib/x86/ -L$S/develop/lib/x86 -L$PWD/syslibs/develop/lib/x86 -L$PWD/syslibs/lib/x86"
else
 S=/root/sysroot-x64/boot/system
 CXX="/root/gen-x64/cross-tools-x86_64/bin/x86_64-unknown-haiku-g++ --sysroot=/root/sysroot-x64"
 LIB="-L$S/develop/lib -L$S/lib"
fi
$CXX -std=c++17 -Wno-multichar -O2 -c Editor.cpp implementation.cc
echo "$CXX -Wl,--gc-sections,-soname,_APP_ -o RenkuHWP Editor.o implementation.o lib.a $LIB -ltracker -lbe -lgnu -lbsd -lnetwork -lstdc++ -lgcc_s" > link
echo "${CXX%%g++ *}strip RenkuHWP" >> link
BUILD
lib=target/$target-unknown-haiku/release/librenkuos_hwp.a
[ -s "$lib" ] || { echo "Run bash native/intel-rust.sh first" >&2; exit 1; }
docker cp "$lib" "$ct:$d/lib.a"
docker exec -w "$d" "$ct" bash -e link
mkdir -p "dist/$arch"
docker cp "$ct:$d/RenkuHWP" "dist/$arch/RenkuHWP"
COPYFILE_DISABLE=1 tar --no-xattrs -cf - -C native HWP.rdef -C "$PWD/dist/$arch" RenkuHWP | docker exec -i haiku-builder bash -c '
 set -eu
 W=$(mktemp -d); cd "$W"; tar xf -
 G=/root/renku-arm64-work/generated.arm64
 T=$G/objects/linux/arm64/release/tools
 export LD_LIBRARY_PATH=$G/objects/linux/lib
 RC=$T/rc/rc; [ -x $RC ] || RC=$T/rc
 $RC -o app.rsrc HWP.rdef >&2
 $T/xres -o RenkuHWP app.rsrc >&2
 cat RenkuHWP; cd /; rm -rf "$W"' >"dist/$arch/ready"
mv "dist/$arch/ready" "dist/$arch/RenkuHWP"
chmod +x "dist/$arch/RenkuHWP"
