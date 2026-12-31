#!/bin/sh
# Samples StackPort's idle cost: the app process, its webview helpers and every service it
# supervises. Run it against the BUNDLE (not `pnpm tauri dev`) with every service started and
# the window open but untouched.
#
#   sh scripts/measure-idle.sh [seconds]      # default 60
#
# Prints one table: process, pid, mean %CPU, peak RSS. Nothing is written outside /tmp.
set -eu
DURATION="${1:-60}"
INTERVAL=2
SAMPLES=$((DURATION / INTERVAL))
TMP="$(mktemp -d "${TMPDIR:-/tmp}/stackport-idle.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

pids_for() {
  # $1: a pgrep pattern; prints one pid per line, never fails the script when nothing matches.
  /usr/bin/pgrep -f "$1" 2>/dev/null || true
}

collect() {
  # $1 label, $2 pattern
  for pid in $(pids_for "$2"); do
    printf '%s %s\n' "$1" "$pid" >> "$TMP/targets"
  done
}

: > "$TMP/targets"
# Created up front: a duration shorter than one interval takes no sample at all, and the
# summary below must still print an empty table rather than fail on a missing file.
: > "$TMP/samples"
collect app        '/Applications/StackPort.app/Contents/MacOS/StackPort'
collect webview    'StackPort.*WebKit'
collect nginx      '/Applications/StackPort/services/nginx'
collect php-fpm    '/Applications/StackPort/services/php'
collect mysqld     '/Applications/StackPort/services/mysql'

if [ ! -s "$TMP/targets" ]; then
  echo "No StackPort process found. Start StackPort.app (the bundle) and its services first." >&2
  exit 1
fi

echo "sampling ${SAMPLES} times every ${INTERVAL}s…" >&2
i=0
while [ "$i" -lt "$SAMPLES" ]; do
  while read -r label pid; do
    # ps prints %cpu as a fraction of one core, rss in KiB; a dead pid simply prints nothing.
    /bin/ps -o %cpu=,rss= -p "$pid" 2>/dev/null | while read -r cpu rss; do
      printf '%s %s %s %s\n' "$label" "$pid" "$cpu" "$rss" >> "$TMP/samples"
    done
  done < "$TMP/targets"
  i=$((i + 1))
  sleep "$INTERVAL"
done

printf '\n%-10s %-8s %10s %12s\n' PROCESS PID "MEAN %CPU" "PEAK RSS"
sort -u -k1,2 "$TMP/targets" | while read -r label pid; do
  /usr/bin/awk -v l="$label" -v p="$pid" '
    $1 == l && $2 == p { c += $3; n += 1; if ($4 > peak) peak = $4 }
    END { if (n > 0) printf "%-10s %-8s %10.2f %9.1f MB\n", l, p, c / n, peak / 1024 }
  ' "$TMP/samples"
done
printf '\n%-10s %-8s %10s %12s\n' TOTAL '' '' ''
/usr/bin/awk '{ c[$1 " " $2] += $3; n[$1 " " $2] += 1; if ($4 > peak[$1 " " $2]) peak[$1 " " $2] = $4 }
  END { for (k in n) { tc += c[k] / n[k]; tp += peak[k] }
        printf "%-10s %-8s %10.2f %9.1f MB\n", "all", "", tc, tp / 1024 }' "$TMP/samples"
