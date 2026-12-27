#!/bin/sh
set -eu
g++ -std=c++17 -O2 -Wall -Wextra Editor.cpp implementation.cc librenkuos_hwp.a -Wl,--gc-sections -ltracker -lbe -lgnu -lbsd -lnetwork -o "RenkuHWP"
strip "RenkuHWP"
rc -o HWP.rsrc HWP.rdef
xres -o 'RenkuHWP' HWP.rsrc
mimeset -f 'RenkuHWP'
