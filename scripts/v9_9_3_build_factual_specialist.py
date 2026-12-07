#!/usr/bin/env python3
"""Compose a research specialist from two compatible frozen-backbone artifacts.

The legacy Choice and Score paths retain all base weights and calibrators.
Only the factual relation cross branch and NLI head come from the donor.
Version 2 and the section marker force legacy readers to reject this artifact.
"""
import argparse
import hashlib
import json
import struct
from pathlib import Path


def decode(raw):
    if len(raw) < 50 or raw[:8] != b"ALRSR1\0\0" or hashlib.sha256(raw[:-32]).digest() != raw[-32:]:
        raise ValueError("Invalid ALRSR1 integrity")
    version, size, meta_len = struct.unpack_from("<HII", raw, 8)
    if version != 1 or size != len(raw)-46 or not 0 < meta_len <= size-4:
        raise ValueError("Expected a legacy version 1 artifact")
    return json.loads(raw[18:18+meta_len]), raw[18+meta_len:-32]


def compose(base_raw, donor_raw):
    base, payload = decode(base_raw)
    donor, donor_payload = decode(donor_raw)
    b, d = base["v95"], donor["v95"]
    if payload != donor_payload or any(base.get(k)!=donor.get(k) for k in set(base)|set(donor) if k not in ("v95","provenance")):
        raise ValueError("Donor backbone mismatch")
    if any(b.get(k)!=d.get(k) for k in set(b)|set(d) if k not in ("v96","w_nli","b_nli","model_tag")):
        raise ValueError("Donor changed shared representation or operating points")
    be,de=b["v96"],d["v96"]
    if any(be.get(k)!=de.get(k) for k in set(be)|set(de) if k!="noul_cross") or not be.get("noul_cross") or not de.get("noul_cross") or be.get("factual_relation") or de.get("factual_relation"):
        raise ValueError("Donor relation branch mismatch")
    be["factual_relation"]={"cross":de["noul_cross"],"w_nli":d["w_nli"],"b_nli":d["b_nli"]}
    b["model_tag"]="v99_3_factual_specialist_research"
    base["provenance"]["trained_on"]="v9_9_3_factual_specialist_composition"
    metadata=json.dumps(base,ensure_ascii=False,separators=(",",":")).encode("utf-8")
    body=struct.pack("<I",len(metadata)|0x80000000)+metadata+payload
    raw=b"ALRSR1\0\0"+struct.pack("<HI",2,len(body))+body
    return raw+hashlib.sha256(raw).digest()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--base",type=Path,required=True)
    p.add_argument("--donor",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    p.add_argument("--audit",type=Path,required=True)
    a=p.parse_args()
    if a.out.exists() or a.audit.exists(): raise ValueError("Experiment exists")
    base,donor=a.base.read_bytes(),a.donor.read_bytes()
    raw=compose(base,donor)
    with a.out.open("xb") as f: f.write(raw)
    digest=lambda b:hashlib.sha256(b).hexdigest()
    report={"schema":1,"development_only":True,"formal_qualification":False,"base_sha256":digest(base),"donor_sha256":digest(donor),"candidate_sha256":digest(raw),"artifact":a.out.as_posix(),"base_bytes":len(base),"artifact_bytes":len(raw),"container_version":2,"legacy_section_rejection_marker":True,"legacy_weights_and_operating_points_preserved":True}
    with a.audit.open("x",encoding="utf-8") as f: json.dump(report,f,indent=2); f.write("\n")
    print(json.dumps(report))


if __name__=="__main__": main()
