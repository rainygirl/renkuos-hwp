#!/bin/sh
set -e

ARCH="$1"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${2:-0.51.0-1}"
CONTAINER="${CONTAINER:-haiku-builder}"
PACKAGE_TOOL="${PACKAGE_TOOL:-/root/renku-arm64-work/generated.arm64/objects/linux/arm64/release/tools/package/package}"

case "$ARCH" in
	arm64|x86_64) NAME=renkuhwp; PKGARCH="$ARCH"; REQUIRES=haiku ;;
	x86) NAME=renkuhwp_x86; PKGARCH=x86_gcc2; REQUIRES=haiku_x86 ;;
	*) echo "usage: $0 arm64|x86_64|x86 [version]" >&2; exit 1 ;;
esac
case "$VERSION" in
	*-*) ;;
	*) echo "$0: the version needs a revision, as in 1.1.0-1" >&2; exit 1 ;;
esac
PROVIDES_VERSION="${VERSION%-*}"

BINARY="$HERE/dist/$ARCH/RenkuHWP"
[ -f "$BINARY" ] || { echo "$0: no $BINARY -- run build.sh (arm64) or tools/intel.sh $ARCH (Intel) first" >&2; exit 1; }

FILE="$NAME-$VERSION-$PKGARCH.hpkg"
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/renkuhwp-hpkg.XXXXXX")"
REMOTE="/tmp/renkuhwp-hpkg.$$"
trap 'rm -rf "$STAGE"; docker exec "$CONTAINER" rm -rf "$REMOTE" 2> /dev/null' EXIT

D="$STAGE/root"
mkdir -p "$D/apps" "$D/data/deskbar/menu/Applications" \
	"$D/documentation/packages/$NAME"
cp "$BINARY" "$D/apps/RenkuHWP"
ln -s "../../../../apps/RenkuHWP" "$D/data/deskbar/menu/Applications/RenkuHWP"
DOC="$D/documentation/packages/$NAME"
mkdir -p "$D/data/fonts/ttfonts" "$D/data/licenses"
(cd "$HERE/fonts/hcr"; shasum -a 256 -c ../HCR.sha256)
for f in "$HERE"/fonts/*.ttf "$HERE"/fonts/hcr/*.ttf; do
    cp "$f" "$D/data/fonts/ttfonts/RenkuHWP-${f##*/}"
done
cp "$HERE"/fonts/OFL.txt "$D/data/licenses/RenkuHWP-OFL"
cp "$HERE"/fonts/HCR.md "$D/data/licenses/RenkuHWP-HCR"
cp "$HERE"/native/koreanime/LICENSE "$DOC/koreanime.LICENSE"
cp "$HERE"/LICENSE "$HERE"/NOTICE.md "$HERE"/native/*LICENSE "$HERE"/native/hnc_data.rs "$HERE"/licenses/* "$HERE"/fonts/*LICENSE "$HERE"/fonts/*txt "$HERE"/fonts/HCR.md "$HERE"/FEATURES.md "$DOC/"
mkdir "$DOC/live"
cp "$HERE"/live/*.py "$HERE"/live/*.ps1 "$HERE"/live/*.md "$DOC/live/"
mkdir -p "$D/bin"
cat >"$D/bin/renkuhwp" <<'RUN'
#!/bin/sh
exec /boot/system/apps/RenkuHWP "$@"
RUN
sed 's|"$HOME/config/non-packaged/apps/RenkuHWP"|/boot/system/apps/RenkuHWP|' "$HERE/live/start.sh" > "$D/bin/renkuhwp-live"
find "$D" -type d -exec chmod 755 {} +
find "$D" -type f -exec chmod 644 {} +
chmod 755 "$D/apps/RenkuHWP" "$D"/bin/*

# The x86 build also answers for the plain "renkuhwp" an older install may
# have, so an update moves it over instead of keeping both.
EXTRA_PROVIDES=""
REPLACES=""
if [ "$NAME" != renkuhwp ]; then
	EXTRA_PROVIDES="	renkuhwp = $PROVIDES_VERSION"
	REPLACES="replaces {
	renkuhwp
}"
fi

cat > "$D/.PackageInfo" <<INFO
name			$NAME
version			$VERSION
architecture	$PKGARCH
summary         "Native HWP and HWPX document editor for RenkuOS"
description     "RenkuHWP edits Korean word processor documents on the page. Format text, edit tables and equations, insert images and export PDFs. Includes Hangul fonts. Korean user interface."
vendor			"RENKU"
packager		"RENKU <renku@localhost>"
copyrights		{ "2026 rainygirl" }
licenses		{ "MIT" "RenkuHWP-OFL" "RenkuHWP-HCR" }
urls			{ "https://rainygirl.com/" }

provides {
	$NAME = $PROVIDES_VERSION
	app:renkuhwp = $PROVIDES_VERSION
 cmd:renkuhwp = $PROVIDES_VERSION
 cmd:renkuhwp_live = $PROVIDES_VERSION
$EXTRA_PROVIDES
}

requires {
	$REQUIRES
}
$REPLACES
INFO

docker exec "$CONTAINER" mkdir -p "$REMOTE/root"
COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata -cf - -C "$D" . \
	| docker exec -i "$CONTAINER" tar xf - --no-same-owner -C "$REMOTE/root"
# The Linux build of `package` reads file attributes from its build tree's
# attribute emulation, <generated>/attributes/<inode>/, which keeps the
# attributes of deleted files: a staged file that gets a reused inode would
# carry another file's type, signature or icon into the package. So the
# tool runs with a private copy of its libraries whose emulation uses an
# empty directory of this run: the package carries no file attributes (the
# program's signature, name and icon are its resources), and the shared
# database is neither read nor changed. The path in the library is replaced
# by one of the same length.
LIBDIR="$(dirname "$PACKAGE_TOOL")/../../../../lib"
docker exec -i "$CONTAINER" sh -s "$LIBDIR" "$REMOTE" <<'EOS'
set -e
mkdir -p "$2/lib" && cp "$1"/*.so "$2/lib/"
old=$(grep -ao '/[[:alnum:]/._-]*/attributes' "$2/lib/libroot_build.so" | head -1)
new="$2/a"; while [ ${#new} -lt ${#old} ]; do new="${new}a"; done
[ -n "$old" ] && [ ${#new} -eq ${#old} ] || { echo "cannot redirect $old" >&2; exit 1; }
OLD=$old NEW=$new perl -0777 -pi -e 's/\Q$ENV{OLD}\E\0/$ENV{NEW}\0/' "$2/lib/libroot_build.so"
grep -q "$new" "$2/lib/libroot_build.so" && mkdir "$new"
EOS
# arm64 packages are zlib-compressed: the arm64 kernel once had trouble
# with zstd heaps. The others keep the tool's default (zstd).
COMPRESSION=
[ "$PKGARCH" = arm64 ] && COMPRESSION="-z zlib"
docker exec "$CONTAINER" sh -c "
	set -e
	export LD_LIBRARY_PATH='$REMOTE/lib'
	cd '$REMOTE/root' && '$PACKAGE_TOOL' create -q $COMPRESSION '../$FILE'
	if '$PACKAGE_TOOL' list -a '../$FILE' | grep -q '^ *<'; then
		echo 'the package has file attributes:' >&2
		'$PACKAGE_TOOL' list -a '../$FILE' | grep -B1 '^ *<' >&2; exit 1
	fi"
docker cp "$CONTAINER:$REMOTE/$FILE" "$HERE/dist/$FILE"
echo "$HERE/dist/$FILE"
