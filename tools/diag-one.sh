#!/bin/bash
# Diagnosis only: runs one test class again and again, several at once. Usage: diag-one.sh <class> <seconds> <parallel>
cd "$(dirname "$0")/../GiroCrabApp" || exit 1
BUNDLE=$(find "$(swift build --show-bin-path ${SWIFTARGS:-})/" -maxdepth 1 -name '*.xctest'); XCTEST=$(xcrun --find xctest); O=$(mktemp -d)
export BUNDLE XCTEST O C=$1 END=$(($(date +%s) + $2)) SWIFT_TESTING_ENABLED=0
loop() {
  local n=0 h=0 f=0
  while [ "$(date +%s)" -lt "$END" ]; do
    n=$((n + 1)); l=$O/$1.$n.log; "$XCTEST" -XCTest "GiroCrabUITests.$C" "$BUNDLE" > "$l" 2>&1 & p=$!
    for i in $(seq 1 600); do kill -0 $p 2>/dev/null || break; sleep 0.5; done
    if kill -0 $p 2>/dev/null; then
      h=$((h + 1)); echo "HANG: $(grep started "$l" | tail -1)"; [ $h = 1 ] && { sample $p 5 -file "$l.s" > /dev/null 2>&1; echo "SAMPLE"; grep -oE "[A-Za-z].*\\(in (GiroCrabAppPackageTests|SwiftUI|AppKit)\\)" "$l.s" | grep -vE "deduplicated_symbol|XCT|NSPerformVisually|_layoutSubtree" | sort | uniq -c | sort -rn | grep -E "GiroCrabAppPackageTests" | head -70; echo "SAMPLE-APPKIT"; grep -oE "[-+]?\\[?[A-Za-z_].*\\(in (SwiftUI|AppKit)\\)" "$l.s" | grep -vE "deduplicated_symbol|NSPerformVisually|_layoutSubtree" | sort | uniq -c | sort -rn | head -70; echo "SAMPLE-END"; }
      kill -9 $p; wait $p 2>/dev/null
    else wait $p || { f=$((f + 1)); grep -m1 ' error: ' "$l"; }; fi; grep PROBE "$l"
  done
  echo "RESULT worker $1: runs $n hangs $h failures $f"
}
for w in $(seq 1 "$3"); do loop $w & done; wait
