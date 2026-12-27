#!/bin/sh
# Public rHWP issue 5169 pair. No local document is uploaded.
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -f "$work/review.hwp" "$work/review.hwpx"; rmdir "$work"' EXIT
root=https://raw.githubusercontent.com/edwardkim/rhwp/main
curl -fsSL --max-time 60 "$root/samples/issue5169_viewtext_changetracking.hwp" -o "$work/review.hwp"
curl -fsSL --max-time 60 "$root/tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx" -o "$work/review.hwpx"
(cd "$work"; sha256sum -c - <<'SUMS'
c003cdb0dd9aac5fda9c82d4f3be20a327522cf2deb680dc25134c7c6c8c3462  review.hwp
1c822a1c9962eadf9ae4a68206051c7d1474f811d5401074fbb05de309f36b26  review.hwpx
SUMS
)
RENKU_EXTERNAL_REVIEW="$work" cargo test --locked --ignore-rust-version external_review -- --ignored
