#!/usr/bin/env python3
"""C62: masked joint relation research, with source-bound publisher admission.

The default smoke mode uses authored controlled examples only. Publisher
mode requires an independently pinned approval and exclusion receipt; it
never infers auxiliary labels from three-way NLI. No production artifact.
"""
import argparse
import collections
import json
import subprocess
import tempfile
from pathlib import Path

import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_build_natural_relation_corpus import fold, sha
from v9_9_3_eval_evidence_coverage import FIT as AUTHORED_FIT
from v9_9_3_relation_review_contract import read_json, require, is_digest
from v9_9_3_reconstruct_kit_choice import fingerprint

RELATIONS=('entailment','neutral','contradiction')
AUX=('same_entity','same_predicate','observed','irrelevance','explicit_contradiction')
SEED=104
STEPS=240
BASE_SHA='5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8'

# New controlled holdout families. Each object has two distinct properties.
# These are authored logical labels, not independent annotations or real facts.
REPORT=(
 ('music_stand','en',('The stand is extended.','The stand has reached its extended position.','The stand is not extended.','The stand is collapsed.','The stand might be extended.','The stand is black.'),('The stand is upright.','The stand stands vertically.','The stand is not upright.','The stand is lying sideways.','The stand may be upright.','The stand is made of metal.')),
 ('stencil','en',('The stencil is dry.','No moisture remains on the stencil.','The stencil is not dry.','The stencil is wet.','The stencil might be dry.','The stencil is blue.'),('The stencil is flat.','The stencil has no folds.','The stencil is not flat.','The stencil is bent.','The stencil may be flat.','The stencil is rectangular.')),
 ('estojo_desenho','pt',('O estojo está fechado.','A abertura do estojo está fechada.','O estojo não está fechado.','O estojo está aberto.','O estojo talvez esteja fechado.','O estojo é verde.'),('O estojo está cheio.','O estojo atingiu sua capacidade.','O estojo não está cheio.','O estojo tem espaço livre.','O estojo talvez esteja cheio.','O estojo é de tecido.')),
 ('painel_cenografia','pt',('O painel está montado.','O painel tem suas partes encaixadas.','O painel não está montado.','O painel está desmontado.','O painel talvez esteja montado.','O painel é amarelo.'),('O painel está iluminado.','O painel recebe iluminação.','O painel não está iluminado.','O painel permanece no escuro.','O painel talvez esteja iluminado.','O painel é grande.')),
)


def smoke_rows(families):
    rows=[]
    for family,language,a,b in families:
        for slot,(own,other) in enumerate(((a,b),(b,a))):
            for i in range(6):
                relation='entailment' if i<2 else 'contradiction' if i<4 else 'neutral'
                labels=dict(same_entity=1,same_predicate=int(i!=5),observed=int(i!=4),irrelevance=int(i==5),explicit_contradiction=int(i in (2,3)))
                rows.append(dict(id=f'{family}:{slot}:own:{i}',family=family,language=language,premise=own[i],hypothesis=own[0],relation=relation,aux=labels,kind='exact' if i in (0,2) else 'paraphrase' if i in (1,3) else 'uncertain' if i==4 else 'other_property',conflict_group=f'{family}:{slot}' if i in (1,3) else None))
            # The other predicate is not evidence of this predicate, despite
            # the same entity and potentially similar words.
            for i in (0,1,2,3):
                rows.append(dict(id=f'{family}:{slot}:other:{i}',family=family,language=language,premise=other[i],hypothesis=own[0],relation='neutral',aux=dict(same_entity=1,same_predicate=0,observed=1,irrelevance=1,explicit_contradiction=0),kind='other_predicate',conflict_group=None))
    return rows


def validate_partitions(parts):
    require(set(parts)=={'fit','holdout'} and all(parts.values()),'Invalid partitions')
    all_rows=parts['fit']+parts['holdout'];require(len({r['id'] for r in all_rows})==len(all_rows),'Duplicate pair ID')
    families=[{r['family'] for r in part} for part in parts.values()]
    texts=[{fold(r[k]) for r in part for k in ('premise','hypothesis')} for part in parts.values()]
    require(not families[0]&families[1] and not texts[0]&texts[1],'Cross-partition overlap')
    for r in all_rows:
        require(r['relation'] in RELATIONS and set(r['aux'])==set(AUX),'Invalid supervision schema')
        require(all(v is None or type(v) is int and v in (0,1) for v in r['aux'].values()),'Invalid auxiliary mask')
        require(r['aux']['irrelevance']!=1 or r['relation']=='neutral','Decisive relation marked irrelevant')
        require(r['aux']['explicit_contradiction']!=1 or r['relation']=='contradiction' and all(r['aux'][k]==1 for k in ('same_entity','same_predicate','observed')) and r['aux']['irrelevance']==0,'Invalid explicit contradiction')


def publisher_parts(payload_raw,audit_raw,approval_raw,pin,rights_raw,receipt_raw):
    """Bind training-only approval to the exact C61 source and corpus.

    The external pin is a trust boundary, not a signature or legal judgment.
    No authority is generated here; no auxiliary labels are imported.
    """
    require(is_digest(pin) and sha(approval_raw)==pin,'Untrusted approval')
    p=read_json(payload_raw);a=read_json(audit_raw);approval=read_json(approval_raw);receipt=read_json(receipt_raw)
    require(set(approval)=={'schema','scope','payload_sha256','audit_sha256','rights_document_sha256','exclusion_receipt_sha256','local_training_allowed'},'Invalid approval envelope')
    require(type(approval['schema']) is int and approval['schema']==1 and approval['scope']=='publisher_nli_development_only' and approval['local_training_allowed'] is True,'Publisher training not approved')
    require(approval['payload_sha256']==sha(payload_raw)==a['local_payload_sha256'] and approval['audit_sha256']==sha(audit_raw),'Corpus binding mismatch')
    require(bool(rights_raw.strip()) and approval['rights_document_sha256']==sha(rights_raw) and approval['exclusion_receipt_sha256']==sha(receipt_raw),'Missing or changed rights/exclusion document')
    require(set(receipt)=={'schema','payload_sha256','registry_sha256','registered_text_exclusion_passed'} and type(receipt['schema']) is int and receipt['schema']==1 and receipt['payload_sha256']==sha(payload_raw) and is_digest(receipt['registry_sha256']) and receipt['registered_text_exclusion_passed'] is True,'Independent exclusion receipt missing')
    require(p['development_only'] is True and p['formal_qualification'] is False and a['formal_qualification'] is False and p['source_file_sha256']==a['source_sha256'] and p['source_manifest_sha256']==a['source_manifest_sha256'],'Source lineage mismatch')
    parts={s:[dict(id=r['id'],family=r['family'],language=r['language'],premise=r['premise'],hypothesis=r['hypothesis'],relation=r['annotated_relation'],aux=dict.fromkeys(AUX),kind='publisher_nli',conflict_group=None) for r in rr] for s,rr in p['parts'].items()}
    validate_partitions(parts)
    for s,rr in p['parts'].items():require(fingerprint(rr)==a['partitions'][s]['inventory_sha256'],'Partition inventory mismatch')
    return parts


def capture(probe,base,rows,source):
    raw=json.dumps([{k:r[k] for k in ('id','premise','hypothesis')} for r in rows],ensure_ascii=False,separators=(',',':')).encode()
    with tempfile.TemporaryDirectory(prefix='alr-c62-') as tmp:
        path=Path(tmp)/'pairs.json';path.write_bytes(raw)
        out=json.loads(subprocess.check_output([str(probe.resolve()),str(base.resolve()),str(path)],timeout=300))
    require(out['source_snapshot']==source and out['candidate_sha256']==BASE_SHA and out['inventory_sha256']==sha(raw) and out['feature_schema']=='c62-directed-sentence-interaction-v1' and out['label_order']==list(RELATIONS) and out['research_only'] is True and out['formal_qualification'] is False and out['action_authorized'] is False,'Capture binding mismatch')
    require([r['id'] for r in out['rows']]==[r['id'] for r in rows],'Capture row mismatch')
    usable=[];vectors=[];baseline=[];excluded=[]
    for r,o in zip(rows,out['rows']):
        if o['excluded'] is not None:
            require(o['features'] is None and o['baseline'] is None,'Invalid excluded row');excluded.append(dict(id=r['id'],reason=o['excluded']));continue
        require(isinstance(o['features'],list) and len(o['features'])==1929 and len(o['baseline'])==3,'Feature schema mismatch')
        usable.append(r);vectors.append(o['features']);baseline.append(o['baseline'])
    require(usable,'No usable features')
    x=torch.tensor(vectors,dtype=torch.float32);b=torch.tensor(baseline,dtype=torch.float32)
    require(torch.isfinite(x).all() and torch.isfinite(b).all() and (b>=0).all() and (b<=1).all() and (b.sum(-1)-1).abs().max()<1e-5,'Invalid numerical capture')
    return usable,x,b,excluded,sha(raw)


def targets(rows):
    y=torch.tensor([RELATIONS.index(r['relation']) for r in rows],dtype=torch.long)
    aux=torch.tensor([[r['aux'][k] if r['aux'][k] is not None else -1 for k in AUX] for r in rows],dtype=torch.float32)
    return y,aux


class JointHead(nn.Module):
    def __init__(self,width):
        super().__init__();self.trunk=nn.Sequential(nn.Linear(width,64),nn.LayerNorm(64),nn.GELU());self.relation=nn.Linear(64,3);self.aux=nn.Linear(64,len(AUX))
        nn.init.zeros_(self.relation.weight);nn.init.zeros_(self.relation.bias)

    def forward(self,x,baseline):
        hidden=self.trunk(x)
        return baseline.clamp_min(1e-8).log()+self.relation(hidden),self.aux(hidden)


def masked_loss(relation_logits,aux_logits,y,aux):
    loss=F.cross_entropy(relation_logits,y);active=0;terms=[]
    for i in range(len(AUX)):
        known=aux[:,i]>=0
        if known.any():terms.append(F.binary_cross_entropy_with_logits(aux_logits[known,i],aux[known,i]));active+=1
    if active:loss=loss+.5*torch.stack(terms).mean()
    return loss


def fit(x,b,y,aux):
    torch.manual_seed(SEED);mean=x.mean(0);scale=x.std(0,unbiased=False).clamp_min(.02);z=(x-mean)/scale
    net=JointHead(x.shape[1]);opt=torch.optim.AdamW(net.parameters(),lr=.002,weight_decay=.01)
    rng=torch.Generator().manual_seed(SEED);losses=[]
    for _ in range(STEPS):
        ids=torch.randperm(len(x),generator=rng)[:min(128,len(x))];r,a=net(z[ids],b[ids]);loss=masked_loss(r,a,y[ids],aux[ids]);opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(net.parameters(),1.,error_if_nonfinite=True);opt.step();losses.append(float(loss.detach()))
    return net.eval(),mean,scale,losses


def assess(rows,base,proposed,aux_logits,trained_aux):
    y,a=targets(rows);old=base.argmax(-1);new=proposed.argmax(-1);out={}
    for name,pred in [('baseline',old),('proposed',new)]:
        groups=collections.defaultdict(list)
        for i,r in enumerate(rows):
            if r['conflict_group'] is not None:groups[r['conflict_group']].append(i)
        out[name]=dict(rows=len(rows),correct=int((pred==y).sum()),by_relation={k:dict(rows=int((y==i).sum()),correct=int(((pred==y)&(y==i)).sum())) for i,k in enumerate(RELATIONS)},neutral_decisive_errors=int(((y==1)&(pred!=1)).sum()),conflict_pairs_complete=sum(len(ids)==2 and set(y[ids].tolist())=={0,2} and bool((pred[ids]==y[ids]).all()) for ids in groups.values()),conflict_groups=len(groups))
    out['paired']=dict(recovered=int(((old!=y)&(new==y)).sum()),regressed=int(((old==y)&(new!=y)).sum()),new_neutral_decisive=int(((y==1)&(old==1)&(new!=1)).sum()))
    out['auxiliary']={}
    for i,k in enumerate(AUX):
        known=a[:,i]>=0;pred=aux_logits[:,i]>=0
        out['auxiliary'][k]=dict(trained=bool(trained_aux[i]),known=int(known.sum()),correct=int((pred[known]==a[known,i]).sum()) if trained_aux[i] else None)
    out['observations']=[dict(id=r['id'],kind=r['kind'],language=r['language'],gold=r['relation'],baseline=RELATIONS[int(old[i])],proposed=RELATIONS[int(new[i])]) for i,r in enumerate(rows)]
    return out


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('probe','base','output'):p.add_argument('--'+n,type=Path,required=True)
    p.add_argument('--mode',choices=('smoke','publisher'),default='smoke')
    for n in ('approval','rights','receipt'):p.add_argument('--'+n,type=Path)
    p.add_argument('--approval-sha256');a=p.parse_args();require(not a.output.exists(),'Refuse overwrite')
    root=Path(__file__).resolve().parents[1];inputs={};source=source_snapshot();probe_hash=sha(a.probe.read_bytes());require(sha(a.base.read_bytes())==BASE_SHA,'Unexpected frozen model')
    if a.mode=='smoke':
        require(not any((a.approval,a.rights,a.receipt,a.approval_sha256)),'Unexpected approval in smoke mode');parts={'fit':smoke_rows(AUTHORED_FIT),'holdout':smoke_rows(REPORT)}
    else:
        require(all((a.approval,a.rights,a.receipt,a.approval_sha256)),'Publisher mode blocked: missing independent approval and documents')
        paths={'payload':root/'data/datasets/dev_export/snli/c61-corpus.json','audit':root/'data/audit/v9/v9.9.3/snli-import-c61.json','approval':a.approval,'rights':a.rights,'receipt':a.receipt};raw={k:v.read_bytes() for k,v in paths.items()};inputs={k:sha(v) for k,v in raw.items()};parts=publisher_parts(raw['payload'],raw['audit'],raw['approval'],a.approval_sha256,raw['rights'],raw['receipt'])
    validate_partitions(parts);torch.set_num_threads(4);torch.use_deterministic_algorithms(True)
    fit_rows,x,b,fit_excluded,fit_pin=capture(a.probe,a.base,parts['fit'],source);y,aux=targets(fit_rows)
    require(set(y.tolist())=={0,1,2},'Missing fit relation class');trained_aux=(aux>=0).any(0)
    net,mean,scale,losses=fit(x,b,y,aux);replay,m2,s2,l2=fit(x,b,y,aux)
    require(torch.equal(mean,m2) and torch.equal(scale,s2) and losses==l2 and all(torch.equal(v,replay.state_dict()[k]) for k,v in net.state_dict().items()),'Training reproducibility mismatch')
    # Holdout is captured only after deterministic fitting is complete.
    held,hx,hb,held_excluded,held_pin=capture(a.probe,a.base,parts['holdout'],source)
    with torch.no_grad():
        fr,fa=net((x-mean)/scale,b);hr,ha=net((hx-mean)/scale,hb)
        result={'fit':assess(fit_rows,b,fr,fa,trained_aux),'holdout':assess(held,hb,hr,ha,trained_aux)}
    require(source_snapshot()==source and sha(a.probe.read_bytes())==probe_hash and sha(a.base.read_bytes())==BASE_SHA,'Input identity changed')
    if a.mode=='publisher':require(all(sha(paths[k].read_bytes())==v for k,v in inputs.items()),'Approval or source changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,mode=a.mode,external_corpus_used=a.mode=='publisher',artifact_exported=False,source_snapshot_sha256=source,base_sha256=BASE_SHA,probe_sha256=probe_hash,trainer_sha256=sha(Path(__file__).read_bytes()),input_sha256=inputs,inventory_sha256=fingerprint(parts),capture_sha256={'fit':fit_pin,'holdout':held_pin},excluded={'fit':fit_excluded,'holdout':held_excluded},feature_width=x.shape[1],steps=STEPS,seed=SEED,deterministic_retraining=True,initial_loss=losses[0],final_loss=losses[-1],results=result,limitations=['Smoke mode uses authored synthetic relation dimensions, not real SNLI or independent human review.','Frozen encoder, small shared experimental head; no production integration or formal qualification.','Publisher-only training masks all auxiliary dimensions; no neutral-to-unrelated conversion. Approval pin and receipts are caller trust inputs, not independently authenticated legal or review claims.','Argmax diagnostics are not acceptance decisions or calibrated safety guarantees. Excluded cases are retained in audit and not credited.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2,sort_keys=True);f.write('\n')
    print(json.dumps({k:{i:v for i,v in r.items() if i!='observations'} for k,r in result.items()},indent=2))


if __name__=='__main__':main()
