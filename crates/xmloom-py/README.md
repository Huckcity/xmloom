# xmloom for Python

XSLT 3.0, XPath 3.1 and ISO Schematron in pure Rust — no Java, no Saxon licence.
Validates EU e-invoices (EN 16931, Peppol BIS 3, XRechnung) with the official rule sets.

```python
import xmloom

# XPath 3.1
xmloom.xpath("sum(//line/@qty)", xml)

# XSLT 3.0
out = xmloom.Stylesheet(path="report.xsl").transform(source_path="data.xml").output

# Schematron / e-invoice validation
rules = xmloom.Validator.schematron(path="PEPPOL-EN16931-UBL.sch")
report = rules.validate(path="invoice.xml")
print(report.valid, [(f.id, f.text) for f in report.errors])

# pre-compiled official artefacts (e.g. EN16931-UBL-validation.xslt) work too
en = xmloom.Validator.xslt(path="EN16931-UBL-validation.xslt")
```

See https://github.com/Huckcity/xmloom for conformance numbers and documentation.
