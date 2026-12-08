#!/system/bin/sh
# Keep cloudflared tied to the helper process that launched it. Android may
# kill the helper during an update or uninstall without calling onDestroy();
# without this watchdog the connector would stay connected as an orphan.
parent="$1"
shift

child=""
cleanup() {
  if [ -n "$child" ]; then
    kill "$child" 2>/dev/null
    i=0
    while kill -0 "$child" 2>/dev/null && [ "$i" -lt 2 ]; do
      sleep 1
      i=$((i + 1))
    done
    kill -9 "$child" 2>/dev/null
    wait "$child" 2>/dev/null
  fi
}

trap 'cleanup; exit 143' TERM INT HUP
"$@" < /dev/null &
child=$!

while kill -0 "$child" 2>/dev/null; do
  if ! kill -0 "$parent" 2>/dev/null; then
    cleanup
    exit 0
  fi
  sleep 2
done

wait "$child"
exit $?
