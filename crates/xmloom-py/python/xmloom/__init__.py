"""xmloom: XSLT 3.0, XPath 3.1 and ISO Schematron in pure Rust.

>>> import xmloom
>>> xmloom.xpath("sum(1 to 4)")
[10]
"""
from ._xmloom import (  # noqa: F401
    Stylesheet_ as Stylesheet,
    TransformResult,
    Validator,
    Report,
    Finding,
    xpath,
    transform,
    schematron_to_xslt,
    __version__,
)

__all__ = ["Stylesheet", "TransformResult", "Validator", "Report", "Finding", "xpath", "transform", "schematron_to_xslt", "__version__"]
