#!/usr/bin/env bash
# Прогон Anna на Windows VM: откат к снимку clean (если не задан REUSE_VM_IP),
# деплой Anna.exe + bin/anna.exe + anna-chrome-host.exe + win-verify.ps1,
# запуск e2e проверки через cua-driver и выгрузка скриншотов в .build/vm/.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
STATE=${ANNA_VM_STATE:-$HOME/.local/state/prichal-vm}
OUT_DIR="$ROOT/.build/vm"
mkdir -p "$STATE" "$OUT_DIR"

WIN_VM=${ANNA_WIN_VM:-prichal-win}
WIN_SNAPSHOT=${ANNA_WIN_SNAPSHOT:-clean}
UTM_DOCS="$HOME/Library/Containers/com.utmapp.UTM/Data/Documents"

say() { printf '\033[1m%s\033[0m\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

vm_ssh() {
  local user=$1 ip=$2; shift 2
  ssh -n -q -T -o BatchMode=yes -o StrictHostKeyChecking=accept-new \
    -o UserKnownHostsFile="$STATE/known_hosts" -o ConnectTimeout=5 \
    -o ServerAliveInterval=15 -o ServerAliveCountMax=3 "$user@$ip" "$@"
}

vm_scp() {
  scp -q -o BatchMode=yes -o StrictHostKeyChecking=accept-new \
    -o UserKnownHostsFile="$STATE/known_hosts" "$@"
}

vm_subnets() {
  ifconfig | awk '/^bridge/{b=1} /^[a-z]/ && !/^bridge/{b=0} b && $1=="inet"{sub(/\.[0-9]+$/, "", $2); print $2}'
}

normalize_mac() {
  echo "$1" | tr 'A-F' 'a-f' | sed -E 's/(^|:)0([0-9a-f])/\1\2/g'
}

lease_ip() {
  local mac
  mac=$(normalize_mac "$1")
  { grep -E 'ip_address=|hw_address=' /var/db/dhcpd_leases 2>/dev/null | paste - - | grep -F ",$mac" \
    | grep -oE '[0-9]+(\.[0-9]+){3}' | head -1; } || true
}

arp_ip() {
  local mac net i ip
  mac=$(normalize_mac "$1")
  for net in $(vm_subnets); do
    ping -c 1 -W 1000 "$net.255" >/dev/null 2>&1 || true
    for i in $(seq 2 40); do nc -z -G 1 "$net.$i" 22 >/dev/null 2>&1 & done
  done
  wait
  ip=$(arp -an | grep -F " $mac " | grep -oE '[0-9]+(\.[0-9]+){3}' | head -1) || true
  echo "$ip"
}

qemu_mac() {
  local vm=$1
  ps -axo command= | grep -F "qemu-aarch64-softmmu" | grep -F "$vm" \
    | grep -oE 'mac=([0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}' | head -1 | cut -d= -f2 || true
}

utm_mac() {
  local mac=""
  if [ -r "$UTM_DOCS/$1.utm/config.plist" ]; then
    mac=$(plutil -extract Network.0.MacAddress raw "$UTM_DOCS/$1.utm/config.plist" 2>/dev/null || true)
  fi
  [ -n "$mac" ] || mac=$(qemu_mac "$1")
  [ -n "$mac" ] || mac=$(ps -axo command= | grep -i "qemu-" | grep -oE 'mac=([0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}' | head -1 | cut -d= -f2 || true)
  echo "$mac"
}

utm_wait_status() {
  local vm=$1 want=$2 t0
  t0=$(date +%s)
  until [ "$(utmctl status "$vm" 2>/dev/null)" = "$want" ]; do
    [ $(( $(date +%s) - t0 )) -gt 300 ] && die "$vm не перешла в $want"
    sleep 3
  done
}

utm_start() { (utmctl start "$@" >/dev/null 2>&1 &); }

TARGET_DIR="$ROOT/target/x86_64-pc-windows-msvc/release"
if [ "${SKIP_BUILD:-0}" != 1 ]; then
  say "Кросс-компиляция Windows-бинарников..."
  (cd "$ROOT" && cargo xwin build --release --target x86_64-pc-windows-msvc --bins)
fi

for bin in anna-win.exe anna.exe anna-chrome-host.exe; do
  [ -f "$TARGET_DIR/$bin" ] || die "нет $TARGET_DIR/$bin"
done

user=$(cat "$STATE/win-user" 2>/dev/null) || die "нет $STATE/win-user"

ip="${REUSE_VM_IP:-}"
if [ -z "$ip" ]; then
  if [ "$(utmctl status "$WIN_VM" 2>/dev/null || echo stopped)" != stopped ]; then
    utmctl stop "$WIN_VM" >/dev/null
    utm_wait_status "$WIN_VM" stopped
  fi

  say "Откат $WIN_VM к снимку $WIN_SNAPSHOT и запуск..."
  utmctl snapshot restore "$WIN_VM" --snapshot "$WIN_SNAPSHOT" >/dev/null
  utm_start "$WIN_VM"
  trap 'utmctl stop "$WIN_VM" >/dev/null 2>&1 || true' EXIT

  for _ in $(seq 1 60); do
    mac=$(utm_mac "$WIN_VM")
    if [ -n "$mac" ]; then
      ip=$(lease_ip "$mac")
      [ -n "$ip" ] || ip=$(arp_ip "$mac")
      [ -n "$ip" ] && nc -z -G 2 "$ip" 22 2>/dev/null && break
    fi
    sleep 3
  done
  [ -n "$ip" ] && nc -z -G 2 "$ip" 22 2>/dev/null || die "SSH гостя $WIN_VM не ответил"
fi

say "Копирование бинарников и скрипта проверки на $ip..."
vm_ssh "$user" "$ip" "Stop-Process -Name Anna,charmap -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force -Path 'C:\\Users\\$user\\Anna\\bin' | Out-Null; exit 0"
vm_scp "$TARGET_DIR/anna-win.exe" "$user@$ip:C:/Users/$user/Anna/Anna.exe"
vm_scp "$TARGET_DIR/anna.exe" "$user@$ip:C:/Users/$user/Anna/bin/anna.exe"
vm_scp "$TARGET_DIR/anna-chrome-host.exe" "$user@$ip:C:/Users/$user/Anna/anna-chrome-host.exe"
vm_scp "$ROOT/scripts/vm/win-verify.ps1" "$user@$ip:C:/Users/$user/Anna/win-verify.ps1"

say "Запуск e2e проверки в Windows 11..."
set +e
vm_ssh "$user" "$ip" "powershell -NoProfile -ExecutionPolicy Bypass -File 'C:\\Users\\$user\\Anna\\win-verify.ps1'"
verify_status=$?
set -e

for pair in \
  "C:/Users/$user/Anna/review-empty.png|$OUT_DIR/win-review-empty.png" \
  "C:/Users/$user/Anna/comment-panel.png|$OUT_DIR/win-comment-panel.png" \
  "C:/Users/$user/Anna/review-with-note.png|$OUT_DIR/win-review-with-note.png" \
  "C:/Users/$user/AppData/Local/Anna/Exports/1/1.png|$OUT_DIR/win-export-1.png"
do
  src=${pair%%|*}
  dst=${pair#*|}
  vm_scp "$user@$ip:$src" "$dst" || true
done

say "Скриншоты сохранены в $OUT_DIR"
exit "$verify_status"
