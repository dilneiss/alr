"""Offline probe: can a real NLI model judge Noul propositions? (dev only)"""
import json,re,hashlib
from pathlib import Path
import numpy as np, onnxruntime as ort
from tokenizers import Tokenizer

ROOT=Path(__file__).resolve().parent.parent
NLI=ROOT/"models/semantic/minilmv2-l6-mnli"
tok=Tokenizer.from_file(str(NLI/"tokenizer.json")); tok.enable_truncation(max_length=512)
sess=ort.InferenceSession(str(NLI/"model.onnx"),providers=["CPUExecutionProvider"])
labels=list(json.loads((NLI/"config.json").read_text(encoding="utf-8"))["id2label"].values())
IDX={l:i for i,l in enumerate(labels)}
MSG=["texto","mensagem","mensagem_cliente","texto_cliente","message","body","descricao","assunto","query","utterance","input"]
def qtext(v):
    if isinstance(v,str): return v.strip()
    if isinstance(v,dict):
        for k in MSG:
            if isinstance(v.get(k),str) and v[k].strip(): return v[k].strip()
        for x in v.values():
            if isinstance(x,dict):
                r=qtext(x)
                if r: return r
        return ". ".join(x for x in v.values() if isinstance(x,str))
    return ""
def part(app):
    if int(hashlib.sha256(app.encode()).hexdigest()[:8],16)%100<70: return "dev"
    b=int(hashlib.sha256(("kit-jev-v2-partitions:"+app).encode()).hexdigest()[:16],16)%100
    return "calibration" if b<40 else ("validation" if b<70 else "sealed")

cat=json.load(open(ROOT/"data/kit_jev_100.json",encoding="utf-8"))
checks=[]
for a in cat["apps"]:
    if not a.get("modelo") or part(a["id"])!="dev": continue
    for c in a.get("casos",[]):
        for qid,q in c["request"]["questions"].items():
            exp=c["esperado"].get(qid)
            if q["type"]!="noul" or exp is None: continue
            truth = exp if isinstance(exp,bool) else bool(exp)
            checks.append({"q":qtext(c["request"]["state"]),"instr":q.get("instructions") or "","exp":truth})
print("dev noul checks:",len(checks))

def infer(pairs):
    out=[]
    for i in range(0,len(pairs),32):
        es=tok.encode_batch(pairs[i:i+32])
        w=max(len(e.ids) for e in es)
        ids=np.zeros((len(es),w),dtype=np.int64); m=np.zeros((len(es),w),dtype=np.int64)
        for r,e in enumerate(es):
            ids[r,:len(e.ids)]=e.ids; m[r,:len(e.attention_mask)]=e.attention_mask
        lg=sess.run(None,{"input_ids":ids,"attention_mask":m})[0]
        p=np.exp(lg-lg.max(1,keepdims=True)); p/=p.sum(1,keepdims=True)
        out.extend(p)
    return out

def hyp_variants(instr):
    i=instr.strip()
    core=re.sub(r'^o que (a pessoa|o usuário|o cliente)\s+(pediu|quer|fez)\s*','',i,flags=re.I).strip()
    core=core.rstrip('?').strip()
    return {
      "raw": i,
      "declarative": "A pessoa pediu para "+core[0].lower()+core[1:] if core else i,
      "sentence": "O pedido: "+core if core else i,
    }

variants=["raw","declarative","sentence"]
scores={v:[] for v in variants}
for c in checks:
    for v,h in hyp_variants(c["instr"]).items():
        scores[v].append((c["q"],h))

def evaluate(name,pairs,truths,thr=0.5):
    probs=infer(pairs)
    pe=np.array([p[IDX["entailment"]] for p in probs]); pc=np.array([p[IDX["contradiction"]] for p in probs])
    yes=pe>=thr
    t=np.array(truths)
    tp=int(((yes)&(t)).sum()); fp=int(((yes)&(~t)).sum()); fn=int(((~yes)&(t)).sum()); tn=int(((~yes)&(~t)).sum())
    yesp=tp/max(tp+fp,1); nop=tn/max(tn+fn,1)
    print(f"{name:12s} thr={thr:.2f} yes_prec={yesp*100:5.1f}% no_prec={nop*100:5.1f}% recall_yes={tp/max(tp+fn,1)*100:5.1f}% acc={(tp+tn)/len(t)*100:5.1f}% (tp{tp} fp{fp} fn{fn} tn{tn})")
    return pe,pc

truths=[c["exp"] for c in checks]
for v in variants:
    pairs=scores[v]
    for thr in (0.5,0.6,0.7,0.8):
        evaluate(v,pairs,truths,thr)
