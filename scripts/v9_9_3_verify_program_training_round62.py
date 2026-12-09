#!/usr/bin/env python3
"""Independently reload all weights; reproduce the pointer fit on CPU.

No external or sealed data is opened. Comparison is tensor-exact, not a
comparison of archive metadata. Preserve the first training artifacts.
"""
import json,random
from pathlib import Path
import torch
from v9_9_3_train_proposition_compiler_round59 import (
    Compiler,ArcParser,ROOT,DIR,MANIFEST,ROLE_FREEZE,checked,sha,load,make_examples,fit,metrics
)
from v9_9_3_train_symbol_linker_round61 import Linker
from v9_9_3_train_program_verifier_round62 import Verifier

REPORTS={"pointer-101":"41ac2aab59eea71e433ea2000a8bf33556a34df52a2ace3b82aa8868ae6af610","abstract-104":"60c38b85c36f10405d9b4261f39556cd3a2aa7db01780ddfc6ad709120178bec"}
LINK="e59425ff8daedab21b755cb4a21a5e863a957a97559a2b8f06193bb45c64909e"
VERIFY="24d8649ae0e0912872dd092bfde2dfae2f02f51059336ec30e6b12e51b88992c"

def main():
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE))
    mapping=json.loads(checked(role/"mapping.json",frozen["mapping_sha256"]))
    init=role/f"seed-{frozen['selected']}.pt";checked(init,frozen["weights"][frozen["selected"]])
    output=ROOT/"target/round62/reproduction";output.mkdir(parents=True,exist_ok=False)
    def new_model(kind):
        return Compiler(ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),kind)
    def state(path,digest):
        checked(path,digest);s=torch.load(path,map_location="cpu",weights_only=True)
        assert all(torch.isfinite(t).all().item() for t in s.values())
        return s
    dev=load("dev",manifest);verification={}
    for name,h in REPORTS.items():
        d=ROOT/"target/round59"/name;r=json.loads(checked(d/"results.json",h));s=state(d/"weights.pt",r["weights_sha256"])
        model=new_model(r["kind"]);model.load_state_dict(s);model.eval()
        m,obs=metrics(dev,model,mapping["vocab"],"cpu")
        assert all(m[k]==r["metrics"][k] for k in m)
        assert obs==r["observations"],"Individual CPU replay mismatch"
        verification[name]=dict(weight_sha256=r["weights_sha256"],tensors=len(s),observations_exact=len(obs))
    for name,d,report_hash,key,ctor,filename in [
        ("linker",ROOT/"target/round61/symbol-linking",LINK,"linker_weight_sha256",Linker,"linker.pt"),
        ("verifier",ROOT/"target/round62/program-verification",VERIFY,"weight_sha256",Verifier,"verifier.pt")]:
        r=json.loads(checked(d/"results.json",report_hash));s=state(d/filename,r[key]);ctor().load_state_dict(s)
        verification[name]=dict(weight_sha256=r[key],tensors=len(s))
    # Repeat the complete smaller pointer training with exactly the pinned
    # input, initial state, seeds and original training code.
    r=json.loads(checked(ROOT/"target/round59/pointer-101/results.json",REPORTS["pointer-101"]))
    assert sha((ROOT/"scripts/v9_9_3_train_proposition_compiler_round59.py").read_bytes())==r["source_sha256"]
    torch.manual_seed(r["seed"]);random.seed(r["seed"])
    model=new_model("pointer");model.encoder.load_state_dict(torch.load(init,map_location="cpu",weights_only=True))
    model=fit(model,make_examples(load("train",manifest),"pointer",mapping["vocab"]),r["seed"],r["epochs"],"cpu")
    old=state(ROOT/"target/round59/pointer-101/weights.pt",r["weights_sha256"])
    reproduced=model.state_dict();mismatches=[k for k in old if not torch.equal(old[k],reproduced[k])]
    dest=output/"pointer-reproduced.pt";torch.save(reproduced,dest)
    result=dict(development_only=True,official_validation_read=False,weights=verification,pointer_retrained=dict(seed=r["seed"],epochs=r["epochs"],tensors=len(old),mismatched_tensors=mismatches,exact=not mismatches,weights_sha256=sha(dest.read_bytes())))
    p=output/"results.json"
    with p.open("x",encoding="utf8") as f:json.dump(result,f,sort_keys=True,indent=2)
    print(json.dumps(result,indent=2),flush=True)
    if mismatches:raise SystemExit(2)
if __name__=="__main__":main()
