#!/usr/bin/env python3
"""Repeat corrected span-graph training exactly; verify frozen observations."""
import json,random
from pathlib import Path
import torch
from v9_9_3_train_span_graph_round63b import ArcParser,SpanGraph,ROOT,DIR,ROLE_FREEZE,checked,sha,read,prepare,fit,infer,metric
MANIFEST="d19cb83f3f08cc2bfca7e1ebf1efec75faf6e850e5e44c4df15bb769aa8e98fc"
REPORT="c91ed8b05e2cb36ae27654c118acca6c1487a3529700cd02b02b87a792483e51"
def main():
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(101);random.seed(101)
    m=json.loads(checked(DIR/"manifest.json",MANIFEST))
    r=json.loads(checked(ROOT/"target/round63b/whole/results.json",REPORT))
    assert sha((ROOT/"scripts/v9_9_3_train_span_graph_round63b.py").read_bytes())==r["source_sha256"]
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE))
    mapping=json.loads(checked(role/"mapping.json",frozen["mapping_sha256"]))
    init=role/f"seed-{frozen['selected']}.pt";checked(init,frozen["weights"][frozen["selected"]])
    train,dev=[prepare(read(DIR/(p+".jsonl"),m["partitions"][p]["sha256"]),mapping["vocab"]) for p in ("train","dev")]
    parser=ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"]));parser.load_state_dict(torch.load(init,map_location="cpu",weights_only=True))
    model=fit(SpanGraph(parser,"whole"),train,r["seed"],r["steps"])
    oldpath=ROOT/"target/round63b/whole/weights.pt";checked(oldpath,r["weights_sha256"]);old=torch.load(oldpath,map_location="cpu",weights_only=True)
    current=model.state_dict()
    mismatches=[k for k in old if not torch.equal(old[k],current[k])]
    assert set(old)==set(current) and all(torch.isfinite(v).all().item() for v in current.values())
    obs=infer(model,dev);same=json.dumps(obs,sort_keys=True)==json.dumps(r["observations"],sort_keys=True)
    out=ROOT/"target/round63b/reproduction";out.mkdir(parents=True,exist_ok=False)
    w=out/"weights.pt";torch.save(current,w)
    result=dict(development_only=True,manifest_sha256=MANIFEST,original_report_sha256=REPORT,original_weights_sha256=r["weights_sha256"],reproduced_weights_sha256=sha(w.read_bytes()),seed=r["seed"],steps=r["steps"],tensor_count=len(old),mismatched_tensors=mismatches,observations_exact=same,observation_count=len(obs),metrics=metric(dev,obs,set(m["heldout_surface_forms"])))
    dest=out/"results.json"
    with dest.open("x",encoding="utf8") as f:json.dump(result,f,sort_keys=True,indent=2)
    print(result,flush=True)
    if mismatches or not same:raise SystemExit(2)
if __name__=="__main__":main()
