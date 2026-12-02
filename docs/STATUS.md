# xmloom status

Pure-Rust XSLT 3.0 + XPath 3.1 + ISO Schematron engine. Flagship use: EU e-invoice
validation (EN 16931, Peppol BIS 3, XRechnung 3.0) without Java/Saxon.

## Layout
- `crates/xmloom` — library: `xml/` (parser, tree, serializer), `xdm/` (types, values,
  casting, comparison), `xpath/` (parser, evaluator, function library, regex, formatting),
  `xslt/` (compiler incl. packages, runtime, patterns, xsl:number, output sink),
  `schematron/` (Schematron → XSLT compiler, SVRL summary).
- `crates/xmloom/tests/fixtures` — owned fixtures (359 XPath expressions, 24 stylesheets)
  with Saxon-generated expected results (`bench/scripts/gen_fixtures.py`); run by `cargo test`.
- `crates/xmloom-cli` — `xmloom` binary (Saxon-style transform flags incl. `-lib:`, `xpath`,
  `schematron`, `validate` batch mode, `einvoice` with rules fetched at pinned commits).
- `bench/runner` — conformance drivers (`runner qt3`, `runner xslt30`; `runner profile` is Unix-only, build with `--profile profiling`).
- `bench/scripts/einvoice_judge.py` — independent judge vs Saxon-HE (saxonche) + SchXslt.
- `bench/corpus/` (gitignored): fetched by `bench/scripts/fetch_corpora.sh` at pinned commits.
- `bench/tools/` (gitignored): SchXslt, Saxon-compiled Peppol/CEN/XRechnung XSLT.

## How to measure
```
cargo build --release
bench/scripts/iterate.sh qt3       # W3C QT3; prints regressions against the previous run
bench/scripts/iterate.sh xslt30    # W3C XSLT 3.0 suite
bench/.venv/bin/python bench/scripts/einvoice_judge.py   # 7 rule sets vs Saxon-HE 13.1
bench/.venv/bin/python bench/scripts/perf_bench.py
bench/.venv/bin/python bench/scripts/report.py           # README tables
```

## Numbers (final runs of this build, 30 Nov 2026)
- QT3 (XPath 3.1): 21,561 / 21,855 = 98.7 %
- XSLT 3.0 suite: 7,160 / 8,165 = 87.7 % (packages and backwards-compat counted;
  streaming, schema-aware, XML 1.1, d-o-e = n/a)
- E-invoicing vs Saxon-HE 13.1: 3,818 / 3,818 SVRL identical over 7 rule sets
  (2,653 distinct documents); unit expectations met equally; xmloom faster on every set.
- XSLT throughput (14.6 MB): xmloom faster on all 5 stylesheets, identical output.

## Surfaces
- CLI `xmloom`; Python (crates/xmloom-py, maturin, abi3); WASM (crates/xmloom-wasm)
  + browser demo in web/ (Pages workflow builds web/pkg); npm package in npm/.
- CI: .github/workflows/ci.yml (fmt, clippy -D warnings, tests on 3 OSes, wasm, python),
  release.yml (5 binaries, wheels, npm tarball on v* tags), pages.yml.

## Publishing
- Public at github.com/Huckcity/xmloom; v0.1.0 released (5 binaries, 4 wheels, npm tarball);
  demo live at huckcity.github.io/xmloom (Pages workflow on push to main).
- Published v0.1.0 on crates.io (`xmloom`, `xmloom-cli`), PyPI (`xmloom`, 4 abi3 wheels),
  and npm (`@huckcity/xmloom`; unscoped `xmloom` is blocked by npm's typosquatting filter).
  `release.yml` also supports OIDC trusted publishing gated on `PUBLISH_CRATES`,
  `PUBLISH_PYPI` and `PUBLISH_NPM` repo variables.

## Next
- Package static checks (XTSE3010/3025/3070 …) — the declarations area is 75.6 %.
- XSLT long tail: xsl:merge edge cases, remaining error codes, CDATA/encoding splitting.
- regex-classes (~120 tests) need Unicode-version-specific category tables.

## Community & Integration Issues (2026-12-02)

- `gflohr/e-invoice-eu` issue #702 (open, validator docs listing): https://github.com/gflohr/e-invoice-eu/issues/702
- `akretion/factur-x` issue #105 (open, optional Schematron backend): https://github.com/akretion/factur-x/issues/105
- `pretix/python-drafthorse` issue #119 (open, optional Schematron validation): https://github.com/pretix/python-drafthorse/issues/119
- `Quittio/quittio` issue #4 (open, optional zero-JVM validation driver): https://github.com/Quittio/quittio/issues/4
