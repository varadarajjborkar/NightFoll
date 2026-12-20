import json,math,sys,random
"""Paired McNemar for planner arms: python scripts/planner_paired.py DIR  (DIR holds N,P,A,B,W,W2,W3 .json from ab_eval)."""
D=sys.argv[1]
def mc(a,b):
    n10=sum(1 for x,y in zip(a,b) if x and not y); n01=sum(1 for x,y in zip(a,b) if y and not x); n=n10+n01
    if n==0: return n10,n01,1.0
    k=min(n10,n01); return n10,n01,min(1,2*sum(math.comb(n,i) for i in range(k+1))/2**n)
def load(f):
    d=json.load(open(f))['sets']; return {s:{r['id']:r for r in v['per_row']} for s,v in d.items()}
arms={k:load(D+'/'+k+'.json') for k in ['N','P','A','B','W','W2','W3']}
print("means (exact / wrong_action)")
for s in ['sealed','heldout','pointer']:
    for k,v in arms.items():
        if s not in v: continue
        rows=v[s].values(); n=len(v[s])
        print(s,k,n,round(100*sum(r['exact'] for r in rows)/n,1),round(100*sum(r['wrong_action'] for r in rows)/n,1))
def pair(x,y,s,key):
    ids=sorted(set(arms[x][s])&set(arms[y][s]))
    a=[int(arms[x][s][i][key]>=1) for i in ids]; b=[int(arms[y][s][i][key]>=1) for i in ids]
    n10,n01,p=mc(a,b)
    rnd=random.Random(1); d=[b[i]-a[i] for i in range(len(ids))]
    bs=sorted(sum(rnd.choice(d) for _ in d)/len(d) for _ in range(2000))
    return len(ids),n10,n01,p,100*sum(d)/len(d),100*bs[50],100*bs[1949]
for y in ['W2','W3','P']:
  for s in ['sealed','heldout','pointer']:
    for key in ['exact','wrong_action']:
        n,n10,n01,p,m,lo,hi=pair('W',y,s,key)
        print(f"W vs {y} {s} {key}: n={n} W-only={n10} {y}-only={n01} p={p:.3f} diff({y}-W)={m:+.1f} [{lo:+.1f},{hi:+.1f}]")
for s in ['sealed','heldout','pointer']:
    n,n10,n01,p,m,lo,hi=pair('W2','W3',s,'exact'); print(f"W2 vs W3 {s} exact p={p:.3f} diff {m:+.1f}")
