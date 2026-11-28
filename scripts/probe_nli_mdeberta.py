"""Compare NLI model quality on the dev Noul checks (offline probe)."""
import json,re,hashlib,sys
from pathlib import Path
import numpy as np, onnxruntime as ort
from tokenizers import Tokenizer

ROOT=Path(__file__).resolve().parent.parent
slug=sys.argv[1] if len(sys.argv)>1 else "mdeberta-mnli"
M=ROOT/f"models/semantic/{slug}"
tok=Tokenizer.from_file(str(M/"tokenizer.json")); tok.enable_truncation(max_length=512)
sess=ort.InferenceSession(str(M/"model.onnx"),providers=["CPUExecutionProvider"])
labels=list(json.loads((M/"config.json").read_text(encoding="utf-8"))["id2label"].values())
IDX={l:i for i,l in enumerate(labels)}
print(slug,"labels",labels,"inputs",[i.name for i in sess.get_inputs()])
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
LIMIT=int(__import__("os").environ.get("LIMIT","0"))
checks=[]
for a in cat["apps"]:
    if not a.get("modelo") or part(a["id"])!="dev": continue
    for c in a.get("casos",[]):
        for qid,q in c["request"]["questions"].items():
            exp=c["esperado"].get(qid)
            if q["type"]!="noul" or exp is None: continue
            checks.append({"q":qtext(c["request"]["state"]),"instr":q.get("instructions") or "","exp":bool(exp)})
def core(i):
    i=i.strip().rstrip('?')
    i=re.sub(r'^o que (a pessoa|o usuário|o cliente)\s+(pediu|quer|fez)\s*','',i,flags=re.I)
    i=re.sub(r'\(ex\..*?\)','',i,flags=re.I)
    return i.strip().rstrip('?').strip()
def infer(pairs):
    out=[]
    for i in range(0,len(pairs),8):
        es=tok.encode_batch(pairs[i:i+8]); w=max(len(e.ids) for e in es)
        ids=np.zeros((len(es),w),dtype=np.int64); m=np.zeros((len(es),w),dtype=np.int64)
        for r,e in enumerate(es):
            ids[r,:len(e.ids)]=e.ids; m[r,:len(e.attention_mask)]=e.attention_mask
        feeds={"input_ids":ids,"attention_mask":m}
        if any(x.name=="token_type_ids" for x in sess.get_inputs()):
            feeds["token_type_ids"]=np.zeros_like(ids)
        lg=sess.run(None,feeds)[0]
        p=np.exp(lg-lg.max(1,keepdims=True)); p/=p.sum(1,keepdims=True); out.extend(p)
    return np.array(out)
t=np.array([c["exp"] for c in checks])
if LIMIT:
    checks=checks[:LIMIT]; t=np.array([c["exp"] for c in checks])
print("dev noul:",len(t),"positives",int(t.sum()))
for name,tpl in [("zero_shot","Este pedido é sobre {}."),("raw","{}")]:
    P=infer([(c["q"],tpl.format(core(c["instr"]) if name=="zero_shot" else c["instr"])) for c in checks])
    pe=P[:,IDX["entailment"]]
    pos,neg=pe[t],pe[~t]
    auc=(np.sum(pos[:,None]>neg[None,:])+0.5*np.sum(pos[:,None]==neg[None,:]))/(len(pos)*len(neg))
    print(f"{name:10s} auc={auc:.3f} mean_pos={pos.mean():.3f} mean_neg={neg.mean():.3f}")
    for thr in (0.2,0.3,0.4,0.5,0.6):
        yes=pe>=thr
        tp=int((yes&t).sum()); fp=int((yes&~t).sum()); fn=int((~yes&t).sum()); tn=int((~yes&~t).sum())
        print(f"   thr={thr:.1f} yes_prec={tp/max(tp+fp,1)*100:5.1f}% no_prec={tn/max(tn+fn,1)*100:5.1f}% recall_yes={tp/max(tp+fn,1)*100:5.1f}% acc={(tp+tn)/len(t)*100:5.1f}%")
