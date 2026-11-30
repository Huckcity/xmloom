# xmloom status

Pure-Rust XSLT 3.0 + XPath 3.1 + ISO Schematron engine. Flagship use: EU e-invoice
validation (EN 16931, Peppol BIS 3) without Java/Saxon.

## Layout
- `crates/xmloom` — library: `xml/` (parser, tree, serializer), `xdm/` (types, values,
  casting, comparison), `xpath/` (parser, evaluator, function library, regex, formatting),
  `xslt/` (compiler, runtime, patterns, xsl:number, output sink), `schematron/`
  (Schematron → XSLT compiler, SVRL summary).
- `crates/xmloom-cli` — `xmloom` binary (Saxon-style transform flags, `xpath`, `schematron`,
  `validate` batch mode).
- `bench/runner` — conformance drivers (`runner qt3`, `runner xslt30`, `runner profile`).
- `bench/scripts/einvoice_judge.py` — independent judge vs Saxon-HE (saxonche) + SchXslt.
- `bench/corpus/` (gitignored): qt3tests, xslt30-test, eInvoicing-EN16931, peppol-bis-invoice-3.
- `bench/tools/` (gitignored): SchXslt, Saxon-compiled Peppol XSLT.

## How to measure
```
cargo build --release
./target/release/runner qt3            # W3C QT3, XPath 3.1 applicable tests
./target/release/runner xslt30         # W3C XSLT 3.0 suite (no streaming/schema/packages)
cd bench && .venv/bin/python scripts/einvoice_judge.py   # vs Saxon-HE 13.1
```

## Numbers (final runs of this build)
- QT3 (XPath 3.1): 21,555 / 21,855 = 98.6 %
- XSLT 3.0 suite: 6,849 / 7,721 = 88.7 % (streaming, schema-aware, packages, XPath 1.0 compat = n/a)
- E-invoicing vs Saxon-HE 13.1 (bench/scripts/einvoice_judge.py): 3,378 / 3,378 SVRL identical
  (EN16931 UBL 1150, CII 24 official XSLT; Peppol UBL 688, CII 366, CEN UBL 1150 from .sch);
  rule-author unit expectations met equally by both engines; xmloom batch time ≤ Saxon.
- XSLT throughput (bench/scripts/perf_bench.py, 14.6 MB): xmloom faster on all 5 stylesheets, identical output.

## Surfaces
- CLI `xmloom` (crates/xmloom-cli); Python (crates/xmloom-py, maturin, abi3); WASM (crates/xmloom-wasm)
  + browser demo in web/ (Pages workflow builds web/pkg); npm package skeleton in npm/.
- CI: .github/workflows/ci.yml (fmt, clippy -D warnings, tests on 3 OSes, wasm, python),
  release.yml (5 binaries, wheels, npm tarball on v* tags), pages.yml.

## Publishing (not done; needs approval)
- Repo is local only. Public push, v0.1.0 tag, Pages, PyPI/npm/crates.io are pending.

## Next
- XSLT long tail: xsl:merge edge cases, remaining error codes, CDATA/encoding splitting.
- Packages (xsl:package/use-package) would unlock ~330 more tests.
- XRechnung (KoSIT) rule set as a sixth judged corpus.
