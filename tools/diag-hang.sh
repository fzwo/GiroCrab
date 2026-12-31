#!/bin/bash
# Diagnosis only: each XCTest class in its own process as in swift-test-split.sh; samples a process that hangs.
cd "$(dirname "$0")/../GiroCrabApp" || exit 1
export O=$RUNNER_TEMP/hang; mkdir -p "$O"
BUNDLE=$(find "$(swift build --show-bin-path)/" -maxdepth 1 -name '*.xctest'); XCTEST=$(xcrun --find xctest); export BUNDLE XCTEST SWIFT_TESTING_ENABLED=0
serial=$(grep -rl '^// test: serial-defaults' Tests | xargs grep -hoE 'class [A-Za-z0-9_]+ *: *XCTestCase' | sed -E 's/class ([A-Za-z0-9_]+).*/\1/' | sort -u | paste -sd'|' -)
swift test list --skip-build | grep / | grep -v ')$' | cut -d/ -f1 | sort -u | grep -vE "\.($serial)$" > "$O/units"
cat > "$O/one.sh" <<'X'
#!/bin/bash
u=${1%%#*}; r=${1##*#}; l=$O/$u.$r.log
"$XCTEST" -XCTest "$u" "$BUNDLE" > "$l" 2>&1 & p=$!
for i in $(seq 1 240); do kill -0 $p 2>/dev/null || break; sleep 1; done
if kill -0 $p 2>/dev/null; then
  echo "HANG $u round $r after ${i}s"; tail -3 "$l"
  sample $p 3 -file "$O/$u.$r.sample" > /dev/null 2>&1; sed -n 1,140p "$O/$u.$r.sample"; kill -9 $p
fi
X
chmod +x "$O/one.sh"; end=$(($(date +%s) + 2100)); r=0
while [ "$(date +%s)" -lt $end ]; do r=$((r + 1)); sed "s/$/#$r/" "$O/units" | xargs -P "$(sysctl -n hw.ncpu)" -I{} "$O/one.sh" {}; echo "round $r done $(date +%T)"; done
