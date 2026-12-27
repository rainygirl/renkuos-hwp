#!/bin/sh
set -eu
mkdir -p .build
exec qemu-system-aarch64 -M virt -cpu host -accel hvf -smp 4 -m 4096 \
 -bios "$(brew --prefix)/share/qemu/edk2-aarch64-code.fd" -device qemu-xhci,id=usb \
 -drive file="$1",if=none,id=d,format=qcow2,snapshot=on -device usb-storage,bus=usb.0,drive=d \
 -device usb-kbd,bus=usb.0 -device usb-tablet,bus=usb.0 \
 -netdev user,id=n,hostfwd=tcp:127.0.0.1:2296-:22 -device virtio-net-pci,netdev=n \
 -device virtio-gpu-pci,xres=1440,yres=900 -display none -serial file:.build/serial.log -qmp unix:/tmp/rhwp.qmp,server,nowait
