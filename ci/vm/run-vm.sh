#!/usr/bin/env bash
# CI only: install a wexplorer Windows ISO in a QEMU/KVM VM (UEFI, no
# network), let it sign in, and collect what ci/vm/collect.ps1 writes to a
# second disk. Screenshots of the VM's screen are taken all along.
#   run-vm.sh ISO OUTDIR [TIMEOUT_MINUTES]
set -euo pipefail
iso=$(realpath "$1")
out=$(realpath -m "$2")
timeout_min=${3:-120}
mkdir -p "$out/screens"
work=$(mktemp -d)
cd "$work"

qemu-img create -q -f qcow2 system.qcow2 64G
# The results disk: MBR, one FAT32 partition labelled WEXRESULTS.
truncate -s 512M results.img
parted -s results.img mklabel msdos mkpart primary fat32 1MiB 100%
mformat -i results.img@@1M -F -v WEXRESULTS ::
cp /usr/share/OVMF/OVMF_VARS_4M.fd vars.fd

qemu-system-x86_64 \
  -machine q35,accel=kvm -cpu host -smp 4 -m 6144 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
  -drive if=pflash,format=raw,file=vars.fd \
  -device ahci,id=ahci \
  -drive id=system,file=system.qcow2,if=none,format=qcow2,cache=unsafe -device ide-hd,drive=system,bus=ahci.0,bootindex=1 \
  -drive id=results,file=results.img,if=none,format=raw -device ide-hd,drive=results,bus=ahci.1 \
  -drive id=cd,file="$iso",if=none,media=cdrom,readonly=on -device ide-cd,drive=cd,bus=ahci.2,bootindex=0 \
  -nic none -vga std -usb -device usb-tablet \
  -display none -qmp unix:qmp.sock,server=on,wait=off \
  -pidfile qemu.pid -daemonize

qmp() {
  printf '{"execute":"qmp_capabilities"}\n%s\n' "$1" | socat -t 2 - UNIX-CONNECT:qmp.sock >/dev/null 2>&1 || true
}
shot() {
  qmp "{\"execute\":\"screendump\",\"arguments\":{\"filename\":\"$work/s.ppm\"}}"
  [ -f s.ppm ] && convert s.ppm "$out/screens/$1.png" 2>/dev/null && rm -f s.ppm || true
}
running() { kill -0 "$(cat qemu.pid)" 2>/dev/null; }

start=$(date +%s)
# "Press any key to boot from CD or DVD": only on the first boot.
for i in $(seq 1 40); do
  qmp '{"execute":"human-monitor-command","arguments":{"command-line":"sendkey ret"}}'
  sleep 1
done
n=0
while running; do
  elapsed=$(( $(date +%s) - start ))
  if [ "$elapsed" -gt $(( timeout_min * 60 )) ]; then
    echo "VM still running after $timeout_min minutes; stopping it"
    shot "timeout"
    kill "$(cat qemu.pid)" || true
    break
  fi
  n=$((n + 1))
  shot "$(printf '%03d-%04ds' "$n" "$elapsed")"
  sleep 45
done
echo "VM stopped after $(( ($(date +%s) - start) / 60 )) minutes"
sleep 2
mcopy -n -s -i results.img@@1M '::*' "$out/" || echo "nothing on the results disk"
ls -la "$out"
