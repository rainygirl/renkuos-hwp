#!/bin/sh
# Source builds only. Downloads unmodified HCR files, never executes them.
set -eu
cd "$(dirname "$0")"
url=https://raw.githubusercontent.com/dsolver-el/hwpx-template-engine/b0aeaadb1ad3b7915418d09a9debc354dd5c060b/src/main/resources/fonts/hcr
tmp=$(mktemp -d ./hcr.XXXXXX)
trap 'rm -f "$tmp"/*.ttf; rmdir "$tmp"' EXIT
for name in HANBatang.ttf HANBatangB.ttf HANDotum.ttf HANDotumB.ttf; do
    curl -fsSL --max-time 180 --retry 2 "$url/$name" -o "$tmp/$name"
done
(cd "$tmp"; shasum -a 256 -c ../HCR.sha256)
mkdir -p hcr
mv "$tmp"/*.ttf hcr/
