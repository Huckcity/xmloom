// Runs xmloom (WebAssembly) off the main thread.
import init, * as xm from './pkg/xmloom_wasm.js';

const ready = init();
const handles = new Map();

const PEPPOL_BASE = 'https://raw.githubusercontent.com/OpenPEPPOL/peppol-bis-invoice-3/master/rules/sch/';
const RULESETS = {
  'en16931-ubl': { kind: 'xslt', url: 'rules/EN16931-UBL-validation.xslt', label: 'EN 16931 (UBL)' },
  'en16931-cii': { kind: 'xslt', url: 'rules/EN16931-CII-validation.xslt', label: 'EN 16931 (CII)' },
  'peppol-ubl': { kind: 'sch', url: PEPPOL_BASE + 'PEPPOL-EN16931-UBL.sch', label: 'Peppol BIS Billing 3.0 (UBL)' },
  'peppol-cii': { kind: 'sch', url: PEPPOL_BASE + 'PEPPOL-EN16931-CII.sch', label: 'Peppol BIS Billing 3.0 (CII)' },
  'xrechnung-ubl': { kind: 'sch', url: 'rules/XRechnung-UBL.sch', label: 'XRechnung 3.0 (KoSIT, UBL)' },
  'xrechnung-cii': { kind: 'sch', url: 'rules/XRechnung-CII.sch', label: 'XRechnung 3.0 (KoSIT, CII)' },
};

async function ruleset(id) {
  if (handles.has(id)) return handles.get(id);
  const r = RULESETS[id];
  const res = await fetch(r.url);
  if (!res.ok) throw new Error(`could not load ${r.label} rules (${res.status})`);
  const text = await res.text();
  const t0 = performance.now();
  const h = r.kind === 'sch' ? xm.compileSchematron(text, null) : xm.compileStylesheet(text);
  const entry = { handle: h, compileMs: performance.now() - t0, label: r.label };
  handles.set(id, entry);
  return entry;
}

self.onmessage = async (ev) => {
  const { id, op, args } = ev.data;
  try {
    await ready;
    let result;
    if (op === 'version') {
      result = xm.version();
    } else if (op === 'validate') {
      const out = [];
      for (const rs of args.rulesets) {
        const entry = await ruleset(rs);
        const t0 = performance.now();
        const r = JSON.parse(xm.validate(entry.handle, args.xml, true));
        out.push({ ruleset: rs, label: entry.label, compileMs: entry.compileMs, runMs: performance.now() - t0, ...r });
      }
      result = out;
    } else if (op === 'transform') {
      const t0 = performance.now();
      result = JSON.parse(xm.transformOnce(args.xslt, args.xml || null, null, args.initialTemplate || null));
      result.ms = performance.now() - t0;
    } else if (op === 'xpath') {
      const t0 = performance.now();
      result = { output: xm.xpath(args.expr, args.xml || null), ms: performance.now() - t0 };
    } else if (op === 'schematron-to-xslt') {
      result = xm.schematronToXslt(args.sch);
    }
    self.postMessage({ id, ok: true, result });
  } catch (e) {
    self.postMessage({ id, ok: false, error: String(e && e.message ? e.message : e) });
  }
};
