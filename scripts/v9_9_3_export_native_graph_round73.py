#!/usr/bin/env python3
"""Export existing corrected QA-SRL graph and test native CPU parity.
No training or new model selection. Only the existing corrected development
partition is used for parity; the old contaminated split is never loaded.
"""
import argparse,json,subprocess,hashlib,collections
from pathlib import Path
import torch
from v9_9_3_train_span_graph_round63 import ArcParser,SpanGraph,prepare,infer,batch
from v9_9_3_train_ud_role_parser_round51 import checked
ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/"target/round73"
MODEL_SHA="e7b90beae2dc863434989a52ce7b508a167e713cbdeae2522326bcd7cdcf6045"
MAP_SHA="06943094d076aebc52d622517689b4691dd261be24d59f1e5d623b1b95a8e8ca"
SPLIT_SHA="d19cb83f3f08cc2bfca7e1ebf1efec75faf6e850e5e44c4df15bb769aa8e98fc"
def sha(b):return hashlib.sha256(b).hexdigest()
def load():
    mapping=json.loads(checked(ROOT/"target/round51/role-heads/mapping.json",MAP_SHA))
    p=ROOT/"target/round63b/whole/weights.pt";checked(p,MODEL_SHA)
    model=SpanGraph(ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),"whole")
    model.load_state_dict(torch.load(p,map_location="cpu",weights_only=True));model.eval()
    return mapping,model
def export(mapping,model):
    state=model.state_dict()
    names=[n for n in state if not n.startswith(("parser.label.","parser.pos.","start.","end."))]
    tensors={n:dict(shape=list(state[n].shape),values=state[n].flatten().tolist()) for n in names}
    assert all(torch.isfinite(state[n]).all() for n in names)
    dst=OUT/"graph.json"
    with dst.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-GRAPH-1",vocabulary=mapping["vocab"],tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    print("export",len(tensors),dst.stat().st_size,sha(dst.read_bytes()),flush=True)
    return dst
@torch.no_grad()
def parity(mapping,model,exe,weight,name):
    d=ROOT/"target/round63b/qasrl"
    manifest=json.loads(checked(d/"manifest.json",SPLIT_SHA))
    rows=[json.loads(l) for l in checked(d/"dev.jsonl",manifest["partitions"]["dev"]["sha256"]).splitlines()]
    # All original 600 rows, identical whitespace-token input to both.
    data=prepare(rows,mapping["vocab"]);ref=infer(model,data)
    x=[dict(tokens=r["forms"],language=0) for r in rows]
    raw="".join(json.dumps(r,ensure_ascii=False)+"\n" for r in x).encode()
    (OUT/(name+"-inputs.jsonl")).write_bytes(raw)
    proc=subprocess.run([str(exe),str(weight),sha(weight.read_bytes())],input=raw,capture_output=True,check=True)
    (OUT/(name+"-outputs.jsonl")).write_bytes(proc.stdout)
    native=[json.loads(l) for l in proc.stdout.splitlines()];assert len(native)==len(rows)
    observations=[];gold=pred=tp=exact=0;maxerr=0
    for i in range(0,len(data),16):
        w,c,m,_=batch(data[i:i+16]);hs=model.encode(w,c,m)
        for j,r in enumerate(data[i:i+16]):
            y=native[i+j];o=ref[i+j];g={tuple(e) for e in o["gold"]};p={tuple(e) for e in o["predicted"]}
            q={(e["predicate"],e["start"],e["end"],e["role"]) for e in y["edges"]}
            diff=(torch.tensor(y["contextual"])-hs[j,:len(y["tokens"])]).abs().max().item()
            maxerr=max(maxerr,diff);gold+=len(g);pred+=len(q);tp+=len(g&q);exact+=p==q
            observations.append(dict(id=o["id"],max_abs_error=diff,reference_edges=sorted(p),native_edges=sorted(q),gold=sorted(g)))
    report=dict(development_only=True,promotion_eligible=False,source_weights_sha256=MODEL_SHA,mapping_sha256=MAP_SHA,split_sha256=SPLIT_SHA,export_sha256=sha(weight.read_bytes()),binary_sha256=sha(exe.read_bytes()),rows=len(rows),exact_graph_parity=exact,max_abs_error=maxerr,gold=gold,predicted=pred,correct=tp,observations=observations)
    with (OUT/(name+".json")).open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True)
    print({k:v for k,v in report.items() if k!="observations"},flush=True)
def main():
    p=argparse.ArgumentParser();p.add_argument("--binary",type=Path);p.add_argument("--name",default="parity");a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True)
    OUT.mkdir(parents=True,exist_ok=True);mapping,model=load()
    if a.binary:parity(mapping,model,a.binary,OUT/"graph.json",a.name)
    else:export(mapping,model)
if __name__=="__main__":main()
