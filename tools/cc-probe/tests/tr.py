import json,sys,collections,glob,os
def walk(path):
    c=collections.Counter(); keys=collections.defaultdict(collections.Counter); ex={}
    n=0
    for line in open(path):
        n+=1
        d=json.loads(line)
        k=d.get('type','?')
        sub=d.get('subtype') or (d.get('data') or {}).get('type') if isinstance(d.get('data'),dict) else d.get('subtype')
        kk=k+('/'+str(sub) if sub else '')
        if k=='attachment': kk=k+'/'+str((d.get('attachment') or {}).get('type'))
        c[kk]+=1
        for f in d: keys[kk][f]+=1
        ex.setdefault(kk,d)
    return n,c,keys,ex
for path in sys.argv[1:]:
    n,c,keys,ex=walk(path)
    print('==',os.path.basename(path),n,'lines',os.path.getsize(path),'bytes')
    for k,v in c.most_common():
        print(f'  {k:42} x{v:<3} fields: {",".join(sorted(keys[k]))}')
