#!/usr/bin/env python3
"""Build source-separated relation supervision from C22 and controlled contrasts.

ASSIN2 entailment/neutral labels are retained. A negated hypothesis derived
from an annotated entailment is synthetic, not a human contradiction label.
Split connected text groups before derivation; never read qualification data.
"""
import argparse
import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path

from v9_9_3_relation_training_data import build, fingerprint


def key(text):
    return ' '.join(text.casefold().split()).rstrip('.')


def mixed(corpus):
    factual=corpus['factual_nli_train']
    if fingerprint(factual)!=corpus['factual_nli_inventory_sha256'] or corpus.get('development_only') is not True:
        raise ValueError('Corpus lineage mismatch')
    parent={}
    def root(x):
        parent.setdefault(x,x)
        while parent[x]!=x:
            parent[x]=parent[parent[x]];x=parent[x]
        return x
    for r in factual:
        if r['source'] not in ('assin2_tr','assin2_tr_full') or r['gold_relation'] not in ('ENTAILMENT','NEUTRAL'):
            raise ValueError('Unexpected factual source')
        a,b=root(key(r['state'])),root(key(r['proposition']))
        if a!=b:parent[max(a,b)]=min(a,b)
    groups=defaultdict(list)
    for r in factual:groups[root(key(r['state']))].append(r)
    parts={'train':build('train'),'holdout':build('holdout')}
    for family,rows in sorted(groups.items()):
        split='holdout' if int(fingerprint(family)[:8],16)%5==0 else 'train'
        for r in rows:
            a,b=r['state'],r['proposition']; label=0 if r['gold_relation']=='ENTAILMENT' else 1
            def add(p,h,y,kind):
                parts[split].append(dict(state=p,proposition=h,label=y,language='pt',family='assin2:'+fingerprint(family),kind=kind,split=split))
            add(a,b,label,'assin2_annotated')
            if label==0:
                # Explicit sentential negation preserves the hypothesis as a
                # whole. It does not negate a random word or infer absence.
                negative='Não é verdade que '+b.rstrip('. ')+'.'
                add(a,negative,2,'derived_negated_hypothesis')
                add(negative,b,2,'derived_explicit_negation')
    clean={}; conflicts=[]
    for split,rows in parts.items():
        by=defaultdict(list)
        for r in rows:by[(key(r['state']),key(r['proposition']))].append(r)
        clean[split]=[]
        for pair,group in by.items():
            if len({r['label'] for r in group})!=1:conflicts.append({'split':split,'pair_sha256':fingerprint(pair),'rows':len(group)})
            else:clean[split].append(group[0])
    held_texts={key(r[k]) for r in clean['holdout'] for k in ('state','proposition')}
    train=clean['train'];clean['train']=[r for r in train if not held_texts.intersection(key(r[k]) for k in ('state','proposition'))]
    return {**clean,'development_only':True,'formal_qualification':False,'train_sha256':fingerprint(clean['train']),'holdout_sha256':fingerprint(clean['holdout']),'conflicts':conflicts,'cross_split_train_rows_removed':len(train)-len(clean['train']),'counts':{s:dict(Counter(r['kind'] for r in rows)) for s,rows in clean.items()},'limitations':['ASSIN2 annotation has two classes; negation contrasts are synthetic derivatives, not independent contradiction labels.','Within-training holdout is not independent of the pretrained backbone.','Controlled contrasts reuse C11 predicate families and templates.','Exact normalized text isolation does not guarantee paraphrase independence.']}


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--corpus',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    raw=a.corpus.read_bytes();r=mixed(json.loads(raw));r['corpus_sha256']=hashlib.sha256(raw).hexdigest()
    with a.output.open('x',encoding='utf8') as f:json.dump(r,f,ensure_ascii=False,indent=2);f.write('\n')
    print({s:{'rows':len(r[s]),'labels':dict(Counter(x['label'] for x in r[s]))} for s in ('train','holdout')});print('conflicts',len(r['conflicts']),'overlap removed',r['cross_split_train_rows_removed'])


if __name__=='__main__':main()
