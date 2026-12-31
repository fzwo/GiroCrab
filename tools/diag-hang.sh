#!/bin/bash
# Diagnosis only: repeats the parallel phase of swift-test-split.sh unchanged; a watcher samples and
# ends a test process that runs longer than LIMIT seconds. Usage: diag-hang.sh <seconds> [swift args]
cd "$(dirname "$0")/.." || exit 1
total=$1; shift; LIMIT=${LIMIT:-240}; O=${O:-${RUNNER_TEMP:-/tmp}/hang}; mkdir -p "$O"
awk '{print} /^echo "Parallel phase/{print "exit $status"}' scripts/swift-test-split.sh > scripts/diag-split.sh; chmod +x scripts/diag-split.sh
bundle=$(cd GiroCrabApp && find "$(swift build --show-bin-path "$@")/" -maxdepth 1 -name '*.xctest')
watch() {
  while sleep 10; do
    ps -axo pid=,etime=,command= | grep -F -- "$bundle" | grep -E -- '-XCTest GiroCrabUITests\.[A-Za-z0-9_/]+ ' | grep -v grep | while read -r pid et cmd; do
      s=$(awk -F'[:-]' '{t=0; for(i=1;i<=NF;i++) t=t*60+$i; print t}' <<<"$et"); [ "$s" -gt "$LIMIT" ] || continue
      c=$(sed -E 's/.*-XCTest ([^ ]+) .*/\1/' <<<"$cmd"); f="$O/${c//\//.}.$pid.sample"
      echo "HANG $c pid $pid after ${s}s"; sample "$pid" 3 -file "$f" > /dev/null 2>&1; sed -n 1,160p "$f"
      tail -n 4 "${TMPDIR:-/tmp}"/girocrab-swift-tests.*/logs/"${c//\//.}".log; kill -9 "$pid"
    done
  done
}
watch & w=$!; trap 'kill $w' EXIT
end=$(($(date +%s) + total)); r=0
while [ "$(date +%s)" -lt $end ]; do
  r=$((r + 1)); scripts/diag-split.sh "$@" > "$O/run$r.txt" 2>&1; st=$?
  echo "round $r status $st $(date +%T) $(grep -E '^Parallel phase|^error: failed' "$O/run$r.txt" | cut -c1-200 | paste -sd' ' -)"
done
