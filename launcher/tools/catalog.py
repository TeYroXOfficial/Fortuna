# Makes assets/catalog.json from the layer's own option table and Polish texts:
#   python tools/catalog.py <vodka source tree>
import re,json,sys
R=sys.argv[1]
s=open(R+'/crates/larp-game/src/settings.rs',encoding='utf-8').read()
pl=dict((json.loads(f'"{a}"'),json.loads(f'"{b}"')) for a,b in re.findall(r'^\s*"((?:[^"\\]|\\.)*)":\s*"((?:[^"\\]|\\.)*)",?\s*$',open(R+'/launcher/src/locales/pl.ts',encoding='utf-8').read(),re.M))
choices=lambda t:re.findall(r'\bc\("([^"]+)"',t)
nums=lambda t:re.findall(r'-?[\d.]+',t)
consts={n:nums(b) for n,b in re.findall(r'const (\w+): &\[Choice\] = numbers!\[(.*?)\];',s,re.S)}
consts|={n:choices(b) for n,b in re.findall(r'const (\w+): &\[Choice\] = &\[(.*?)\];',s,re.S)}
i=s.index('pub const SETTINGS'); out=[]
body=s[i:s.index('\n];',i)]
body=re.sub(r'^\s*//.*$','',body,flags=re.M)
st=lambda t:re.sub(r'\\\n\s*','',t).replace('\\"','"')
# Both spellings: a literal `Setting { .. }` and the helper calls of the untested page.
for b in re.findall(r'^    Setting \{\n(.*?)^    \},',body,re.S|re.M):
    f=lambda k:re.search(k+r':\s*"((?:[^"\\]|\\.)*)"',b,re.S)
    ch=re.search(r'choices: (?:&\[(.*?)\],\n|(\w+),)',b,re.S)
    env=re.search(r'env: Some\("(\w+)"',b); w=re.search(r'when: When::(\w+)',b)
    out.append(dict(key=f('key')[1],page=re.search(r'Page::(\w+)',b)[1].lower(),label=st(f('label')[1]),about=st(f('about')[1]),choices=choices(ch[1]) if ch and ch[1] is not None else consts.get(ch[2] if ch else '',[]),when=w[1].lower() if w else '?',env=env[1] if env else None))
rest=re.sub(r'^    Setting \{\n.*?^    \},','',body,flags=re.S|re.M)
Q=r'"((?:[^"\\]|\\.)*)"'
for m in re.finditer(r'^    (untested|fov)\(\s*'+Q+r',\s*'+Q+r',\s*'+Q+r',(.*?)\),\n(?=    \w|\s*\Z|\n)',rest+'\n\n',re.S|re.M):
    kind,key,label,about,tail=m.groups()
    inline=re.search(r'&\[(.*)\]',tail,re.S); named=re.search(r'\b([A-Z][A-Z_]{2,})\b',tail)
    ch=consts['FOV'] if kind=='fov' else choices(inline[1]) if inline else consts.get(named[1],[]) if named else []
    w=re.search(r'When::(\w+)',tail)
    out.append(dict(key=key,page='picture' if kind=='fov' else 'untested',label=st(label),about=st(about),choices=ch,when=w[1].lower() if w else 'now',env=None))
for o in out:
    for k in ('label','about'): o[k+'_pl']=pl.get(o[k]) or pl.get(o[k].rstrip('.'))
print(len(out),'literal; helper lines left:',len([l for l in rest.splitlines() if l.strip()]))
print('in all',len(out),'of',len(re.findall(r'^    (?:untested|fov)\(',rest,re.M))+47); print({k:len(v) for k,v in consts.items()})
print('no choices:',[o['key'] for o in out if not o['choices']]); print('no Polish label:',[o['label'] for o in out if not o['label_pl']]); print('no Polish about:',len([1 for o in out if not o['about_pl']]))
json.dump(out,open('assets/catalog.json','w',encoding='utf-8'),ensure_ascii=False,indent=1)
