#!/bin/sh
# Run a conformance suite, compare with the previous run, print regressions.
# usage: bench/scripts/iterate.sh xslt30|qt3
set -e
suite=${1:-xslt30}
cd "$(dirname "$0")/../.."
cargo build --release -q -p runner 2>&1 | grep -E "^error" -A5 || true
[ -f bench/results/$suite.jsonl ] && cp bench/results/$suite.jsonl bench/results/$suite.prev.jsonl
./target/release/runner $suite --jobs 14 2>&1 | grep TOTAL
python3 - "$suite" <<'PY'
import json, sys
s = sys.argv[1]
def load(f):
    try:
        return {(json.loads(l)['set'], json.loads(l)['name']): json.loads(l) for l in open(f) if l.strip()}
    except FileNotFoundError:
        return {}
a = load('bench/results/%s.prev.jsonl' % s); b = load('bench/results/%s.jsonl' % s)
reg = [k for k in a if a[k]['status'] == 'pass' and b.get(k, {}).get('status') != 'pass']
new = [k for k in b if b[k]['status'] == 'pass' and a.get(k, {}).get('status') != 'pass']
print('newly passing %d, regressions %d' % (len(new), len(reg)))
for k in reg[:25]:
    print('  REG', k, b.get(k, {}).get('detail', '')[:200])
PY
