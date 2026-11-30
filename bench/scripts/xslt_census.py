import sys, os, collections
from lxml import etree
NS='{http://www.w3.org/2012/10/xslt-test-catalog}'
root=sys.argv[1]
cat=etree.parse(os.path.join(root,'catalog.xml'))
c=collections.Counter(); deps=collections.Counter(); asserts=collections.Counter()
for ts in cat.iter(NS+'test-set'):
    d=etree.parse(os.path.join(root,ts.get('file')))
    tsd=d.getroot().find(NS+'dependencies')
    for tc in d.getroot().iter(NS+'test-case'):
        c['total']+=1
        dl=[]
        for dd in [tsd, tc.find(NS+'dependencies')]:
            if dd is None: continue
            for x in dd:
                if isinstance(x.tag,str): dl.append((x.tag.replace(NS,''),x.get('value'),x.get('satisfied','true')))
        for x in dl: deps[x]+=1
        r=tc.find(NS+'result')
        if r is not None:
            for a in r.iter():
                if isinstance(a.tag,str): asserts[a.tag.replace(NS,'')]+=1
print(c); print(deps.most_common(50)); print(asserts.most_common())
