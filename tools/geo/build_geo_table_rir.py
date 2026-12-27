import ipaddress, glob, heapq, datetime
ranges={4:[],6:[]}
for f in sorted(glob.glob('delegated-*.txt')):
    for line in open(f,errors='ignore'):
        p=line.strip().split('|')
        if len(p)<7 or p[2] not in ('ipv4','ipv6') or p[6] not in ('allocated','assigned'): continue
        cc=p[1]
        if len(cc)!=2 or not cc.isalpha() or cc in ('ZZ','EU','AP'): continue
        try:
            if p[2]=='ipv4':
                s=int(ipaddress.IPv4Address(p[3])); ranges[4].append((s,s+int(p[4])-1,cc))
            else:
                net=ipaddress.IPv6Network(f"{p[3]}/{p[4]}",strict=False)
                ranges[6].append((int(net.network_address),int(net.broadcast_address),cc))
        except Exception: pass
def resolve(rs):
    events={}
    for s,e,cc in rs:
        events.setdefault(s,[]).append((e-s,cc,e))
        if e+1 not in events: events[e+1]=[]
    pts=sorted(events); out=[]; active=[]
    for i,x in enumerate(pts):
        for sz,cc,e in events[x]: heapq.heappush(active,(sz,cc,e))
        while active and active[0][2]<x: heapq.heappop(active)
        if active and i+1<len(pts) and pts[i+1]>x:
            cc=active[0][1]
            if out and out[-1][2]==cc and out[-1][1]+1==x: out[-1]=(out[-1][0],pts[i+1]-1,cc)
            else: out.append((x,pts[i+1]-1,cc))
    return out
today=datetime.date.today().isoformat()
lines=[f"# Nextfo geo-country table. Source: RIR delegated statistics (APNIC/ARIN/RIPE NCC/LACNIC/AFRINIC), generated {today}. Country = registry assignment estimate."]
for fam,cls in ((4,ipaddress.IPv4Address),(6,ipaddress.IPv6Address)):
    m=resolve(ranges[fam]); print(fam,len(ranges[fam]),'->',len(m),flush=True)
    lines += [f"{cls(s)},{cls(e)},{cc}" for s,e,cc in m]
open('geo-country.csv','w').write("\n".join(lines)+"\n")
print('done')
