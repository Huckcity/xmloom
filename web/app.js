// UI for the xmloom browser demo. All work happens in worker.js.
const worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
let seq = 0;
const pending = new Map();
worker.onmessage = (ev) => {
  const { id, ok, result, error } = ev.data;
  const p = pending.get(id);
  pending.delete(id);
  if (p) ok ? p.resolve(result) : p.reject(new Error(error));
};
const call = (op, args = {}) => new Promise((resolve, reject) => {
  const id = ++seq;
  pending.set(id, { resolve, reject });
  worker.postMessage({ id, op, args });
});

const $ = (s) => document.querySelector(s);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));

call('version').then((v) => { $('#ver').textContent = 'v' + v; });

// ---------------- validator ----------------
function detect(xml) {
  const m = xml.match(/<(?:[\w.-]+:)?(Invoice|CreditNote|CrossIndustryInvoice)\b[^>]*>/);
  if (!m) return null;
  if (m[1] === 'CrossIndustryInvoice') return 'cii';
  return 'ubl';
}

function shortLoc(loc) {
  // turn /*:Invoice[namespace-uri()='...'][1]/*:Foo[...][2] into /Invoice/Foo[2]
  return loc.replace(/\*:([\w.-]+)\[namespace-uri\(\)='[^']*'\]\[(\d+)\]/g, (_, n, i) => (i === '1' ? n : `${n}[${i}]`))
            .replace(/Q\{[^}]*\}([\w.-]+)\[(\d+)\]/g, (_, n, i) => (i === '1' ? n : `${n}[${i}]`));
}

function severity(f) {
  const flag = (f.flag || '').toLowerCase();
  if (flag === 'warning') return 'warning';
  if (flag === 'information' || flag === 'info') return 'info';
  if (f.kind === 'successful-report' && !flag) return 'info';
  return 'error';
}

let lastSvrl = {};
async function runValidation(xml, name) {
  const syntax = detect(xml);
  const res = $('#result');
  if (!syntax) {
    res.innerHTML = `<div class="error-box">This does not look like a UBL Invoice/CreditNote or a CII CrossIndustryInvoice.</div>`;
    return;
  }
  const sets = [];
  if ($('#rs-en').checked) sets.push(syntax === 'cii' ? 'en16931-cii' : 'en16931-ubl');
  if ($('#rs-peppol').checked) sets.push(syntax === 'cii' ? 'peppol-cii' : 'peppol-ubl');
  if ($('#rs-xr').checked) sets.push(syntax === 'cii' ? 'xrechnung-cii' : 'xrechnung-ubl');
  if (!sets.length) {
    res.innerHTML = `<div class="error-box">Choose at least one rule set.</div>`;
    return;
  }
  res.innerHTML = `<div class="verdict"><span class="stamp busy">Checking</span><span class="meta">${esc(name)} · ${syntax.toUpperCase()} · loading rules and validating…</span></div>`;
  try {
    const t0 = performance.now();
    const out = await call('validate', { xml, rulesets: sets });
    const total = performance.now() - t0;
    let errors = 0, warnings = 0;
    for (const r of out) for (const f of r.findings) { const s = severity(f); if (s === 'error') errors++; else if (s === 'warning') warnings++; }
    lastSvrl = {};
    let html = `<div class="verdict"><span class="stamp ${errors ? 'bad' : 'ok'}">${errors ? 'Rejected' : 'Valid'}</span>
      <span class="meta"><b>${esc(name)}</b> · ${syntax.toUpperCase()}<br><b>${errors}</b> error${errors === 1 ? '' : 's'}, <b>${warnings}</b> warning${warnings === 1 ? '' : 's'} · checked in ${total.toFixed(0)} ms</span></div>`;
    for (const r of out) {
      lastSvrl[r.ruleset] = r.svrl;
      const fs = r.findings.slice().sort((a, b) => ['error', 'warning', 'info'].indexOf(severity(a)) - ['error', 'warning', 'info'].indexOf(severity(b)));
      html += `<div class="rs"><h3>${esc(r.label)} <small>${r.firedRules} rule contexts fired · compiled ${r.compileMs.toFixed(0)} ms · ran ${r.runMs.toFixed(0)} ms · <a href="#" data-svrl="${r.ruleset}">download SVRL</a></small></h3>`;
      if (!fs.length) html += `<p class="clean">No findings — every rule in this set passed.</p>`;
      const groups = new Map();
      for (const f of fs) {
        const key = (f.id || f.test) + '\u0000' + f.text;
        if (!groups.has(key)) groups.set(key, []);
        groups.get(key).push(f);
      }
      for (const list of groups.values()) {
        const f = list[0];
        const sev = severity(f);
        const locs = list.map((x) => shortLoc(x.location));
        const locHtml = locs.length === 1
          ? `<span class="loc">${esc(locs[0])}</span>`
          : `<details class="loc"><summary>${locs.length} locations</summary>${locs.map((l) => esc(l)).join('<br>')}</details>`;
        html += `<div class="finding ${sev}"><span class="code">${esc(f.id || f.test)}${list.length > 1 ? ` <em class="times">×${list.length}</em>` : ''}</span><span class="msg">${esc(f.text.replace(/^\[[^\]]+\]-?\s*/, ''))}</span>${locHtml}</div>`;
      }
      html += `</div>`;
    }
    res.innerHTML = html;
  } catch (e) {
    res.innerHTML = `<div class="error-box">${esc(e.message)}</div>`;
  }
}

$('#result').addEventListener('click', (e) => {
  const a = e.target.closest('[data-svrl]');
  if (!a) return;
  e.preventDefault();
  const blob = new Blob([lastSvrl[a.dataset.svrl] || ''], { type: 'application/xml' });
  const url = URL.createObjectURL(blob);
  const link = Object.assign(document.createElement('a'), { href: url, download: `${a.dataset.svrl}.svrl.xml` });
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
});

const drop = $('#drop');
['dragenter', 'dragover'].forEach((t) => drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.add('over'); }));
['dragleave', 'drop'].forEach((t) => drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.remove('over'); }));
drop.addEventListener('drop', async (e) => {
  const f = e.dataTransfer.files[0];
  if (f) runValidation(await f.text(), f.name);
});
$('#file').addEventListener('change', async (e) => {
  const f = e.target.files[0];
  if (f) runValidation(await f.text(), f.name);
});
document.querySelectorAll('[data-sample]').forEach((b) => b.addEventListener('click', async () => {
  const name = b.dataset.sample;
  // XRechnung (CIUS) and Peppol BIS are alternative profiles on top of EN 16931
  const xr = !!b.dataset.xr;
  $('#rs-xr').checked = xr;
  $('#rs-peppol').checked = !xr;
  const xml = await (await fetch('samples/' + name)).text();
  runValidation(xml, name);
}));

// ---------------- playground ----------------
const SAMPLE_XML = `<orders>
  <order id="A-17" region="north"><line sku="tea" qty="3" price="4.50"/><line sku="cups" qty="6" price="2.10"/></order>
  <order id="B-02" region="south"><line sku="tea" qty="1" price="4.50"/></order>
  <order id="C-44" region="north"><line sku="pot" qty="1" price="19.00"/></order>
</orders>`;
const SAMPLE_XSLT = `<xsl:stylesheet version="3.0"
    xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
    expand-text="yes">
  <xsl:output method="xml" indent="yes"/>
  <xsl:template match="/orders">
    <report>
      <xsl:for-each-group select="order" group-by="@region">
        <xsl:sort select="current-grouping-key()"/>
        <region name="{current-grouping-key()}"
                orders="{count(current-group())}">
          <total>{format-number(sum(current-group()/line ! (@qty * @price)), '#,##0.00')}</total>
        </region>
      </xsl:for-each-group>
    </report>
  </xsl:template>
</xsl:stylesheet>`;
const SAMPLE_XPATH = `let $lines := //line
return map {
  "orders": count(//order),
  "revenue": sum($lines ! (@qty * @price)),
  "top-sku": (sort($lines, (), function($l) { -$l/@qty }) ! string(@sku))[1]
}`;

let mode = 'xslt';
const codes = { xslt: SAMPLE_XSLT, xpath: SAMPLE_XPATH };
$('#pg-xml').value = SAMPLE_XML;
$('#pg-code').value = SAMPLE_XSLT;
document.querySelectorAll('.tabs button').forEach((b) => b.addEventListener('click', () => {
  codes[mode] = $('#pg-code').value;
  mode = b.dataset.mode;
  document.querySelectorAll('.tabs button').forEach((x) => x.setAttribute('aria-selected', String(x === b)));
  $('#pg-code').value = codes[mode];
  $('#pg-code-label').textContent = mode === 'xslt' ? 'Stylesheet' : 'XPath expression';
  $('#pg-code').style.height = mode === 'xslt' ? '' : '140px';
}));

async function runPlayground() {
  const out = $('#pg-out');
  out.classList.remove('err');
  out.textContent = 'Running…';
  try {
    let r;
    if (mode === 'xslt') {
      r = await call('transform', { xslt: $('#pg-code').value, xml: $('#pg-xml').value });
      out.textContent = r.output + (r.messages.length ? '\n\n<!-- xsl:message -->\n' + r.messages.join('\n') : '');
    } else {
      r = await call('xpath', { expr: $('#pg-code').value, xml: $('#pg-xml').value });
      out.textContent = r.output;
    }
    $('#pg-time').textContent = `${r.ms.toFixed(1)} ms in WebAssembly`;
  } catch (e) {
    out.classList.add('err');
    out.textContent = e.message;
    $('#pg-time').textContent = '';
  }
}
$('#pg-run').addEventListener('click', runPlayground);
document.addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === 'Enter' && document.activeElement && document.activeElement.tagName === 'TEXTAREA') runPlayground();
});
runPlayground();
