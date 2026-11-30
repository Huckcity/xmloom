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

## Numbers (latest full runs)
- QT3 (XPath 3.1): 21,530 / 21,855 = 98.5 %
- XSLT 3.0 suite: 6,527 / 7,722 = 84.5 % (streaming, schema-aware, packages excluded as n/a)
- E-invoicing vs Saxon-HE: EN16931-UBL 1150/1150, EN16931-CII 24/24, Peppol-UBL 688/688
  SVRL identical (failed asserts with locations); xmloom batch time ≤ Saxon.

## Next
- XSLT conformance long tail (output/serialization, result-document, error codes, use-when).
- Surfaces: WASM browser validator + playground, Python bindings, Node package, CI, release.
