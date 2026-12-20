import re,sys,glob,json
out=[]
for f in sorted(glob.glob('/Users/you/nightfoll-data/demo/demo-*.log')):
    turns=[];cur=None
    for line in open(f,errors='replace'):
        line=line.rstrip('\n')
        if line.startswith('heard:'):
            cur={'heard':line[7:],'tokens':None,'stages':{},'route':None,'ui_tree':0}
            turns.append(cur);continue
        if cur is None: continue
        if line.startswith('route:'): cur['route']=line[7:]
        m=re.search(r'tokens (\d+)\+(\d+)',line)
        if m and line.startswith('planner:'):
            cur['tokens']=(cur['tokens'] or 0)+int(m.group(1)); cur['gen']=int(m.group(2))
            m2=re.search(r'(\d+) request',line); cur['reqs']=int(m2.group(1))
            cur['tokens_per_req']=int(m.group(1))//cur['reqs']
        if 'ui_tree' in line and line.startswith('  ui_tree'): cur['ui_tree']+=1
        m=re.match(r'\s+(\w[\w ]*?)\s+([\d.]+) ms$',line)
        if m: cur['stages'][m.group(1)]=cur['stages'].get(m.group(1),0)+float(m.group(2))
    out.append((f.split('/')[-1],turns))
json.dump(out,open('/private/tmp/claude-502/s/584994561966/scratchpad/turns.json','w'))
for f,t in out:
    print(f,len(t))
    for i,x in enumerate(t):
        s=x['stages'];print(f"  {i:3d} tok/req={x.get('tokens_per_req')} reqs={x.get('reqs')} ui_tree={x['ui_tree']} ctx={s.get('context',0):.0f} plan={s.get('planner',0):.0f} total={s.get('total',0):.0f} {x['route']}")
