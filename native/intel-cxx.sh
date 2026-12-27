#!/bin/bash
# The timezone adapter is compiled into implementation.cc at final link.
for arg in "$@"; do
 if [[ $arg == src/implementation.cc ]]; then
  while [[ $1 != -o ]]; do shift; done
  exec clang --target="$TARGET" -x c -c /dev/null -o "$2"
 fi
done
exec clang++ "$@"
