# xmloom

**XSLT 3.0, XPath 3.1 and ISO Schematron in pure Rust.** One engine for the command
line, Rust, Python, Node and the browser (WebAssembly), with no JVM and no Saxon licence.

Its flagship use is **EU e-invoice validation**. xmloom runs the official EN 16931
validation artefacts, the Peppol BIS Billing 3.0 rules and Germany's XRechnung rules
natively. On **3,818 of 3,818** validation runs (2,653 distinct test invoices, seven
rule sets), its validation reports (every failed assertion and its location) are
**identical to Saxon-HE's**, and it is faster on every rule set.

**[Try it in the browser →](https://huckcity.github.io/xmloom/)** You can validate an
invoice, or run XSLT and XPath, without anything leaving your machine.

```console
$ xmloom validate --rules EN16931-UBL-validation.xslt invoice.xml
invoice.xml: 2 error(s), 0 other finding(s)
  [fatal] BR-03 [BR-03]-An Invoice shall have an Invoice issue date (BT-2).
      at /*:Invoice[namespace-uri()='urn:oasis:names:specification:ubl:schema:xsd:Invoice-2'][1]
  [fatal] BR-CO-16 [BR-CO-16]-Amount due for payment (BT-115) = Invoice total amount with VAT ...
compiled rules in 123 ms; validated 1 document(s) in 9 ms
```

## Why

XSLT 2.0/3.0 and XPath 3.1 have one complete implementation in wide use: Saxon, on
the JVM. The advanced editions are commercial, and the .NET and C ports are licensed
separately. libxslt, the engine in Python's lxml, PHP, Ruby and the browsers, stops at
XSLT 1.0. Chrome is removing XSLT altogether. Meanwhile:

* **e-invoicing mandates** (EN 16931 across the EU, Peppol, XRechnung in Germany,
  Belgium from 2026, France 2026–27, Poland's KSeF) publish their business rules as
  Schematron compiled to XSLT 2.0. Validating an invoice from Node, Python, Go, a
  browser or a serverless function today means shipping a JVM or a licensed Saxon.
* publishing pipelines (DITA, JATS, DocBook) and many data integrations rely on
  XSLT 3.0 features: grouping, maps, JSON, higher-order functions.

xmloom is a single, permissively licensed (MIT) Rust implementation of the whole
stack, judged against the W3C test suites and against Saxon itself.

## Measured results

Every number in this section comes from a full run of the release build, judged
externally. You can reproduce all of them (see [Reproducing](#reproducing)).

### E-invoice validation: identical to Saxon-HE 13.1

Each document is validated by Saxon-HE (via SaxonC 13.1) and by xmloom. The
SVRL outputs are compared: the multiset of failed assertions and successful
reports, each with its rule id, flag and location, must match exactly, and so must
the number of fired rules. For Schematron sources the two sides use *different
compilers*: Saxon runs the SchXslt-compiled stylesheet, while xmloom compiles the
`.sch` itself. There, locations are compared as nodes (each location XPath is
evaluated by Saxon and canonicalised with `fn:path`).

| rule set | form | documents | identical reports | failed asserts matched | rule-author unit expectations met (xmloom / Saxon) | Saxon (compile + run) | xmloom (process, compile + run) |
|---|---|---:|---:|---:|---:|---:|---:|
| EN 16931 UBL | official compiled XSLT | 1,150 | **1,150** | 21,569 | 1,133 / 1,133 of 1,133 | 1.42 s | **1.31 s** |
| EN 16931 CII | official compiled XSLT | 24 | **24** | 146 | 9 / 9 of 9 | 0.24 s | **0.17 s** |
| Peppol BIS 3 UBL | Schematron source | 688 | **688** | 4,438 | 687 / 687 of 687 | 0.89 s | **0.54 s** |
| Peppol BIS 3 CII | Schematron source | 366 | **366** | 1,260 | 351 / 351 of 351 | 0.38 s | **0.15 s** |
| CEN EN 16931 UBL | Schematron source | 1,150 | **1,150** | 21,497 | 1,068 / 1,068 of 1,133 | 1.73 s | **0.94 s** |
| XRechnung 3.0 UBL | Schematron source | 271 | **271** | 180 | — | 0.33 s | **0.24 s** |
| XRechnung 3.0 CII | Schematron source | 169 | **169** | 182 | — | 0.21 s | **0.16 s** |
| **total** | | **3,818** | **3,818** | **49,272** | | | |

The documents are the example invoices and every unit test shipped with
[eInvoicing-EN16931](https://github.com/ConnectingEurope/eInvoicing-EN16931) and
[peppol-bis-invoice-3](https://github.com/OpenPEPPOL/peppol-bis-invoice-3), plus the
test instances of KoSIT's
[xrechnung-schematron](https://github.com/itplr-kosit/xrechnung-schematron) and
[xrechnung-testsuite](https://github.com/itplr-kosit/xrechnung-testsuite) (UBL invoices,
UBL credit notes and CII). Multi-test files are split into one document per test.
"Unit expectations" are the rule authors' own assertions of which rule must fire or
must stay silent for each test; the XRechnung repositories ship none. The 65
expectations missed on the CEN row are missed identically by both engines: that copy
of the CEN rules (shipped in the Peppol repository) differs from the EN 16931 release
the tests were written for. Times are for the whole suite on one machine (Ryzen 7
5800X); Saxon runs in-process with no JVM start-up, xmloom as one CLI process.

### XSLT throughput against Saxon-HE

Generated 14.6 MB order file. Wall-clock time for parse, compile, transform and
serialise, best of three. Saxon runs in-process (SaxonC is a native image, so there is
no JVM start-up); xmloom runs as a CLI process. Outputs were byte-identical for every
test.

| stylesheet | Saxon-HE 13.1 | xmloom |
|---|---:|---:|
| identity copy (`on-no-match="shallow-copy"`) | 0.95 s | **0.74 s** |
| `for-each-group` + `sum` + `format-number` | 0.58 s | **0.46 s** |
| two-key `xsl:sort` over 60,000 elements | 0.55 s | **0.45 s** |
| template rules + XPath string functions | 0.63 s | **0.53 s** |
| recursive `xsl:function` (fib 24, ~75k calls) | 0.45 s | **0.33 s** |

### W3C conformance

The test suites are [QT3](https://github.com/w3c/qt3tests) (XPath 3.1, run as XPath, so
XQuery-only tests are not applicable) and
[xslt30-test](https://github.com/w3c/xslt30-test). A test counts as passing only if
it produces the expected result, or the exact expected error code. "Wrong error code"
means an error was raised, but not the specified one.

#### XPath 3.1 — W3C QT3 test suite

| area | tests run | pass | fail | wrong error code | pass rate | not applicable |
|---|---:|---:|---:|---:|---:|---:|
| app | 964 | 938 | 26 | 0 | 97.3% | 1193 |
| array | 183 | 181 | 2 | 0 | 98.9% | 26 |
| fn | 9447 | 9285 | 149 | 13 | 98.3% | 1688 |
| map | 219 | 219 | 0 | 0 | 100.0% | 1 |
| math | 149 | 149 | 0 | 0 | 100.0% | 0 |
| misc | 170 | 140 | 30 | 0 | 82.4% | 701 |
| op | 3544 | 3536 | 8 | 0 | 99.8% | 822 |
| prod | 7042 | 6981 | 19 | 42 | 99.1% | 5165 |
| xs | 137 | 132 | 5 | 0 | 96.4% | 27 |
| **total** | **21855** | **21561** | **239** | **55** | **98.7%** | 9966 |

#### XSLT 3.0 — W3C XSLT 3.0 test suite

| area | tests run | pass | fail | wrong error code | pass rate | not applicable |
|---|---:|---:|---:|---:|---:|---:|
| attributes | 1009 | 904 | 101 | 4 | 89.6% | 508 |
| declarations | 1050 | 794 | 190 | 66 | 75.6% | 308 |
| expressions | 666 | 655 | 11 | 0 | 98.3% | 60 |
| functions | 1173 | 1042 | 125 | 6 | 88.8% | 71 |
| instructions | 1413 | 1216 | 153 | 44 | 86.1% | 292 |
| miscellaneous | 2067 | 1784 | 239 | 44 | 86.3% | 1146 |
| types | 787 | 765 | 19 | 3 | 97.2% | 69 |
| **total** | **8165** | **7160** | **838** | **167** | **87.7%** | 4996 |

Not-applicable reasons (XSLT): feature streaming: 2897, spec XSLT20: 1097, feature schema_aware: 686, feature XML_1.1: 64, feature disabling_output_escaping: 33, spec XSLT10 XSLT20: 21, feature xsl-stylesheet-processing-instruction: 18, combinations_for_numbering CIRCLED DIGIT ONE: 17

Optional features that xmloom does not implement are counted as **not applicable**,
not as passes: streaming, schema-awareness, XML 1.1, and disable-output-escaping.
Tests that are specific to XSLT 2.0 behaviour are also not applicable, as are tests
that need the `xml-stylesheet` processing instruction or the circled-digit numbering
sequence. Package and backwards-compatibility tests are run and counted.

## Install

| | |
|---|---|
| CLI | download a binary from [Releases](https://github.com/Huckcity/xmloom/releases) (Linux x86-64/arm64 static, macOS arm64/x86-64, Windows), or `cargo install --git https://github.com/Huckcity/xmloom xmloom-cli` |
| Python | `pip install xmloom` (after the first PyPI release; until then the wheels are attached to GitHub releases) — wheels for Linux, macOS, Windows; abi3, Python ≥ 3.9) |
| JavaScript | `npm install xmloom` (after the first npm release; the package tarball is attached to GitHub releases) — WebAssembly for Node and browsers |
| Rust | `xmloom = { git = "https://github.com/Huckcity/xmloom" }` |

## Usage

### Command line

```console
# turnkey e-invoice validation: detects UBL/CII, fetches the official rules on first use
# (pinned to the exact versions judged above) and caches them in ~/.cache/xmloom/rules
xmloom einvoice --profile peppol invoice.xml          # EN 16931 + Peppol BIS 3
xmloom einvoice --profile xrechnung --format json *.xml   # EN 16931 + XRechnung 3.0
xmloom einvoice --fetch-only --profile xrechnung      # pre-fetch for offline use (--offline)

# XSLT 3.0, with Saxon-compatible flags
xmloom -s:input.xml -xsl:style.xsl -o:out.html param=value ?xpathParam=3
xmloom -xsl:style.xsl -it            # start at xsl:initial-template
xmloom -s:in.xml -xsl:main.xsl -lib:common.xsl   # library packages for xsl:use-package

# XPath 3.1
xmloom xpath -s:invoice.xml 'sum(//cbc:LineExtensionAmount)'

# Schematron: SVRL on stdout; exit code 1 if any assertion with an error flag fails
xmloom schematron -sch:rules.sch -s:doc.xml
xmloom schematron -sch:rules.sch --compile-only > rules.xsl   # inspect the generated XSLT

# batch validation: rules compiled once; .sch or a pre-compiled validation XSLT
xmloom validate --rules PEPPOL-EN16931-UBL.sch --format json invoices/*.xml
xmloom validate --rules EN16931-UBL-validation.xslt --out-dir svrl/ invoices/*.xml
```

### Python

```python
import xmloom

xmloom.xpath("sum(//line/@qty)", xml_text)            # -> [42]
out = xmloom.Stylesheet(path="report.xsl").transform(source_path="data.xml", params={"year": "2026"})
print(out.output, out.messages)

rules = xmloom.Validator.schematron(path="PEPPOL-EN16931-UBL.sch")   # or Validator.xslt(path=...)
report = rules.validate(path="invoice.xml")
if not report.valid:
    for f in report.errors:
        print(f.id, f.text, f.location)
```

### JavaScript / WebAssembly

```js
import init, { compileSchematron, compileStylesheet, validate, transformOnce, xpath } from "xmloom";
await init();
const rules = compileStylesheet(await (await fetch("EN16931-UBL-validation.xslt")).text());
const report = JSON.parse(validate(rules, invoiceXml, /* include SVRL */ false));
// { valid, firedRules, findings: [{ kind, id, flag, location, test, text }], svrl }
```

### Rust

```rust
use xmloom::{schematron, xslt, xml::parser::parse_str, xdm::item::Item};

let rules = schematron::compile_schematron_file("rules.sch".as_ref(), &Default::default())?;
let report = schematron::validate_with(&rules.stylesheet, &parse_str(&invoice)?)?;
for f in report.errors() { println!("{:?} {}", f.id, f.text); }

let ss = xslt::compile_stylesheet_file("style.xsl".as_ref())?;
let mut t = xslt::Transform::new(ss);
t.source = Some(Item::Node(parse_str(&input)?.root()));
println!("{}", t.run()?.serialize()?);
```

## What is implemented

* **XPath 3.1**: the full grammar, all F&O 3.1 functions including maps, arrays,
  higher-order functions, JSON (`parse-json`, `json-to-xml`, `xml-to-json`),
  `serialize` with all output methods, `format-number` / `format-integer` /
  `format-date*`, the XSD/XPath regex dialect (own backtracking engine with
  back-references, Unicode categories and blocks), arbitrary-precision decimals,
  all 19 primitive atomic types and the built-in derived types.
* **XSLT 3.0**: templates and modes (`xsl:mode`, `on-no-match`, `#all`,
  `next-match`, `apply-imports`), packages (`xsl:package`, `xsl:use-package` with
  version ranges, `xsl:expose`, `xsl:accept`, `xsl:override` with `xsl:original`,
  abstract components), XPath 1.0 backwards-compatible mode (`version="1.0"`),
  `xsl:function` (with `cache`), static parameters,
  `use-when` and shadow attributes, `xsl:iterate`, `xsl:try`/`catch`,
  `xsl:for-each-group` (all four grouping kinds, composite keys), `xsl:merge`,
  `xsl:number`, keys (composite, collations), accumulators, `xsl:evaluate`, maps
  (`xsl:map`), `xsl:where-populated` / `on-empty` / `on-non-empty`, text value
  templates, `xsl:result-document`, character maps, `xsl:output` (xml, html,
  xhtml, text, json, adaptive), attribute sets, namespace aliases and import
  precedence.
* **ISO Schematron**: patterns, abstract patterns with parameters, abstract rules
  with `extends`, `let` at every level, phases, diagnostics and properties,
  `include`, and foreign `xsl:function` / `xsl:key`. Schematron is compiled to an
  XSLT 3.0 stylesheet that the same engine runs, and the output is SVRL.
* **XML**: namespace-aware parser with internal and external DTD support (entities,
  default attributes, ID typing) and a serialiser implementing Serialization 3.1.

## Limitations

* **Not implemented:** streaming (`xsl:stream`; `streamable="yes"` is processed
  without streaming), schema-aware processing (`xsl:import-schema`, `validation`,
  `type`), XML 1.1, and `disable-output-escaping`.
* **Packages** work for composing and overriding components, but several of the
  static checks the spec requires on package interfaces (for example XTSE3010,
  XTSE3025 and XTSE3070) are not made, so some invalid package combinations are
  accepted. Library packages are supplied explicitly (`-lib:` on the command line,
  `PackageSource` in Rust); there is no package repository.
* **Collations:** codepoint, HTML ASCII case-insensitive, and a UCA approximation
  (strength levels, numeric ordering) rather than full CLDR tailoring.
* **Unicode data comes from Unicode 16.** About 120 XSLT tests (`regex-classes`)
  enumerate general-category membership as of an older Unicode version, and fail
  for that reason alone.
* **Remaining conformance failures** are mostly error-code precision on invalid
  stylesheets, serialisation corner cases (CDATA splitting for unencodable
  characters, some HTML/XHTML prolog rules) and `xsl:merge` edge cases. The full
  per-test results are produced by `runner` (see below).
* **The WebAssembly build has no file system:** `doc()` and `xsl:include` resolve
  only what you pass in.

## Reproducing

```console
cargo build --release
# corpora are not redistributed: this clones the six of them into bench/corpus/
# at the exact commits the numbers above were measured on
bench/scripts/fetch_corpora.sh

./target/release/runner qt3        # writes bench/results/qt3.jsonl and prints the table
./target/release/runner xslt30     # writes bench/results/xslt30.jsonl

# independent judge (needs Python 3.12 with saxonche and lxml)
uv venv --python 3.12 bench/.venv && uv pip install --python bench/.venv/bin/python saxonche lxml
git clone --depth 1 https://codeberg.org/SchXslt/schxslt bench/tools/dl/schxslt
bench/.venv/bin/python bench/scripts/compile_schxslt.py   # Saxon side of the Schematron suites
bench/.venv/bin/python bench/scripts/einvoice_judge.py
bench/.venv/bin/python bench/scripts/perf_bench.py
bench/.venv/bin/python bench/scripts/report.py   # markdown tables above
```

`cargo test` needs none of this. It includes 359 XPath expressions and 24
stylesheets whose expected results were produced by Saxon-HE
(`bench/scripts/gen_fixtures.py`), so CI compares against the reference
implementation on every push.

## Licence

MIT. The EN 16931 validation artefacts bundled with the web demo are © CEN, licensed
under EUPL-1.2 (see `web/rules/EN16931-LICENSE.txt`). The XRechnung rules bundled
with the demo are © KoSIT, licensed under Apache-2.0 (see
`web/rules/XRechnung-LICENSE.txt`). The Peppol rules are not redistributed: the demo
loads them from OpenPEPPOL's repository, and the CLI fetches every rule set from its
publisher at a pinned commit.
