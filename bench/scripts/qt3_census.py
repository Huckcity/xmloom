import sys, os, collections
from lxml import etree
NS='{http://www.w3.org/2010/09/qt-fots-catalog}'
root=sys.argv[1]
cat=etree.parse(os.path.join(root,'catalog.xml'))
def spec_ok(v):
    toks=v.split()
    for t in toks:
        if t in ('XP31','XP31+','XP30+','XP20+','XP10+','XQ10+ XP20+'): return True
        if t.startswith('XP') and t.endswith('+') and t[2:4] <= '31': return True
        if t=='XP31': return True
    return False
counts=collections.Counter(); asserts=collections.Counter(); feats=collections.Counter(); sets=collections.Counter()
for ts in cat.iter(NS+'test-set'):
    f=os.path.join(root,ts.get('file'))
    d=etree.parse(f)
    tsdeps=d.getroot().findall(NS+'dependency')
    def ok(deps):
        for dp in deps:
            if dp.get('type')=='spec' and not spec_ok(dp.get('value')): return False
        return True
    if not ok(tsdeps): continue
    for tc in d.getroot().iter(NS+'test-case'):
        deps=tc.findall(NS+'dependency')
        if not ok(deps): continue
        counts['total']+=1
        sets[ts.get('name').split('-')[0]]+=1
        for dp in deps+tsdeps:
            if dp.get('type')!='spec': feats[(dp.get('type'),dp.get('value'),dp.get('satisfied','true'))]+=1
        for a in tc.find(NS+'result').iter():
            if isinstance(a.tag,str): asserts[a.tag.replace(NS,'')]+=1
print(counts); print(sets.most_common()); print(asserts.most_common()); print(feats.most_common(40))
