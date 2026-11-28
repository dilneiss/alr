"""Offline probe of Choice scoring formulations (dev partition only).

Not a report artifact: it exists to pick a formulation before writing it into
the runtime. Results are printed, and the chosen one is re-measured in Rust.
"""
import json, re, sys
from pathlib import Path
import numpy as np, onnxruntime as ort
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parent.parent
E5 = ROOT/"models/semantic/e5-small"
tok = Tokenizer.from_file(str(E5/"tokenizer.json"))
sess = ort.InferenceSession(str(E5/"model.onnx"), providers=["CPUExecutionProvider"])
tok.enable_truncation(max_length=512)

def enc(texts, prefix):
    texts=[prefix+t for t in texts]
    out=[]
    for i in range(0,len(texts),32):
        chunk=texts[i:i+32]
        es=tok.encode_batch(chunk)
        w=max(len(e.ids) for e in es)
        ids=np.zeros((len(es),w),dtype=np.int64); m=np.zeros((len(es),w),dtype=np.int64)
        for r,e in enumerate(es):
            ids[r,:len(e.ids)]=e.ids; m[r,:len(e.attention_mask)]=e.attention_mask
        h=sess.run(None,{"input_ids":ids,"attention_mask":m,"token_type_ids":np.zeros_like(ids)})[0]
        mm=m[:,:,None].astype(np.float32)
        v=(h*mm).sum(1)/mm.sum(1)
        v=v/np.maximum(np.linalg.norm(v,axis=1,keepdims=True),1e-12)
        out.append(v)
    return np.vstack(out)

MSG=["texto","mensagem","mensagem_cliente","texto_cliente","message","body","descricao","assunto","query","utterance","input"]
def qtext(v,d=0):
    if isinstance(v,str): return v.strip()
    if isinstance(v,dict):
        for k in MSG:
            if isinstance(v.get(k),str) and v[k].strip(): return v[k].strip()
        for x in v.values():
            if isinstance(x,dict):
                r=qtext(x,d+1)
                if r: return r
        return ". ".join(str(x) for x in v.values() if isinstance(x,str))
    return ""

def segments(desc):
    parts=re.split(r'[:;,]', desc)
    return [p.strip().strip('"“”') for p in parts if len(p.strip())>3]

# load dev choice checks
cat=json.load(open(ROOT/"data/kit_jev_100.json",encoding="utf-8"))
sys.path.insert(0,str(ROOT))
def partition(app):
    import hashlib
    dev_flag=int(hashlib.sha256(app.encode()).hexdigest()[:8],16)%100<70
    if dev_flag: return "dev"
    b=int(hashlib.sha256(("kit-jev-v2-partitions:"+app).encode()).hexdigest()[:16],16)%100
    return "calibration" if b<40 else ("validation" if b<70 else "sealed")

checks=[]
for a in cat["apps"]:
    if not a.get("modelo"): continue
    if partition(a["id"])!="dev": continue
    for c in a.get("casos",[]):
        for qid,q in c["request"]["questions"].items():
            exp=c["esperado"].get(qid)
            if q["type"]!="choice" or exp is None: continue
            if isinstance(exp,list): continue
            checks.append({"q":qtext(c["request"]["state"]),"opts":q["criteria"],"exp":exp})
print("dev checks:",len(checks))

qs=[c["q"] for c in checks]
qv=enc(qs,"query: ")
texts=[]; index=[]
for c in checks:
    for name,desc in c["opts"].items():
        segs=[desc]+segments(desc)
        for s in segs:
            texts.append(s); index.append((len(index),name))
uniq=list(dict.fromkeys(texts))
pv=enc(uniq,"passage: ")
pos={t:i for i,t in enumerate(uniq)}

def variant(fn):
    ok=0; ranks=[]
    for ci,c in enumerate(checks):
        scores={}
        for name,desc in c["opts"].items():
            segs=[desc]+segments(desc)
            sims=[float(qv[ci]@pv[pos[s]]) for s in segs]
            scores[name]=fn(sims)
        best=max(scores,key=scores.get)
        ok+= best==c["exp"]
        ranks.append(sorted(scores,key=scores.get,reverse=True).index(c["exp"])+1)
    return ok/len(checks), np.mean(ranks)

names=["whole","max_seg","top3_mean","min_seg","name_only"]
for name,fn in zip(names,[lambda s:s[0], lambda s:max(s[1:]) if len(s)>1 else s[0], lambda s:float(np.mean(sorted(s[1:],reverse=True)[:3])) if len(s)>1 else s[0], lambda s:min(s), lambda s:s[0]]):
    acc,r=variant(fn)
    print(f"{name:12s} acc={acc*100:5.1f}% mean_rank={r:.2f}")
