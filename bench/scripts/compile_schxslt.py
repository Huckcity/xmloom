#!/usr/bin/env python3
"""Compile the Peppol/CEN Schematron sources with SchXslt (run by Saxon-HE) for the judge.

Expects SchXslt 1.x checked out at bench/tools/dl/schxslt (https://codeberg.org/SchXslt/schxslt).
Writes bench/tools/peppol/<name>.xsl
"""
import os
from saxonche import PySaxonProcessor
B = os.path.join(os.path.dirname(__file__), '..')
pipe_xsl = os.path.join(B, 'tools/dl/schxslt/core/src/main/resources/xslt/2.0/pipeline-for-svrl.xsl')
os.makedirs(os.path.join(B, 'tools/peppol'), exist_ok=True)
with PySaxonProcessor(license=False) as p:
    pipe = p.new_xslt30_processor().compile_stylesheet(stylesheet_file=os.path.abspath(pipe_xsl))
    for name in ['PEPPOL-EN16931-UBL', 'PEPPOL-EN16931-CII', 'CEN-EN16931-UBL']:
        out = pipe.transform_to_string(source_file=os.path.abspath(os.path.join(B, 'corpus/peppol/rules/sch/%s.sch' % name)))
        open(os.path.join(B, 'tools/peppol/%s.xsl' % name), 'w').write(out)
        print(name, len(out))
    xr = os.path.join(B, 'corpus/xrechnung-schematron/src/validation/schematron')
    for name, rel in [('XRechnung-UBL', 'ubl/XRechnung-UBL-validation.sch'), ('XRechnung-CII', 'cii/XRechnung-CII-validation.sch')]:
        out = pipe.transform_to_string(source_file=os.path.abspath(os.path.join(xr, rel)))
        open(os.path.join(B, 'tools/peppol/%s.xsl' % name), 'w').write(out)
        print(name, len(out))
