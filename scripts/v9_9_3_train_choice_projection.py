#!/usr/bin/env python3
"""C51: isolated Choice projection with frozen combined rank and confidence replay.

Fit on legacy development pools and reconstructed Kit development questions.
The Torch surrogate omits Rust structural negation penalties. Its results are
diagnostics; the actual Rust paired evaluation remains mandatory.
"""
import argparse
import json
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

import v9_6_train_pytorch as v96
import v9_8_calibrate_and_train as v98
from v9_9_3_build_factual_specialist import decode
from v9_9_3_build_choice_projection import compose
from v9_9_3_merge_factual_relations import encode
from v9_9_3_train_intent_projection import split_pools, sha, SEED
from v9_9_3_train_choice_combined_rank import kit_rows, missing_intent_group
from v9_9_3_build_mixed_relations import key
from v9_9_3_reconstruct_kit_choice import fingerprint


def make_groups(bundle, kit, limit):
    """Class-disjoint intent and family-disjoint Kit pools; no eval input."""
    if limit < 1:
        raise ValueError('Positive sample limit required')
    groups = kit_rows(kit)
    for name, pool in split_pools(bundle).items():
        split = name.rsplit(':', 1)[1]
        labels = [c['label'] for c in pool['candidates']]
        queries = sorted(pool['queries'], key=lambda q: sha((name + q['text']).encode()))
        # Choose examples in round-robin class order before filling the budget.
        by_label = {label: [] for label in labels}
        for q in queries:
            by_label[q['label']].append(q)
        chosen = []
        for offset in range(max(map(len, by_label.values()))):
            for label in labels:
                if offset < len(by_label[label]):
                    chosen.append(by_label[label][offset])
            if len(chosen) >= limit:
                break
        for i, q in enumerate(chosen[:limit]):
            field = 'primary' if i % 2 == 0 else 'paraphrase'
            row = dict(id=f'{name}:{i}', family=name, query=q['text'],
                       candidates=[c[field] for c in pool['candidates']],
                       gold=labels.index(q['label']), source='intent')
            groups[split].append(row)
    held_text = {key(s) for r in groups['holdout'] for s in [r['query'], *r['candidates']]}
    groups['train'] = [r for r in groups['train']
                       if not held_text.intersection(key(s) for s in [r['query'], *r['candidates']])]
    for split, rows in groups.items():
        if not rows or not {'intent', 'kit'}.issubset({r['source'] for r in rows}):
            raise ValueError('Missing supervision family: ' + split)
        groups[split] = rows + [missing_intent_group(r) for r in rows if r['source'] == 'intent']
        if len({r['id'] for r in groups[split]}) != len(groups[split]):
            raise ValueError('Duplicate group ID')
    return groups


def bounded_rank(cos, offset, cross, app, valid, weights, topk, temperature):
    """Replay dynamic shortlist membership, bounded bonus and full-pool softmax."""
    fast = (weights[0] * cos + offset).masked_fill(~valid, -1e4)
    order = fast.argsort(dim=-1, descending=True, stable=True)[:, :topk]
    selected = torch.zeros_like(valid).scatter(1, order, True) & valid
    mean = (cross * selected).sum(-1, keepdim=True) / selected.sum(-1, keepdim=True)
    final = fast + selected * (weights[3] * (cross - mean).sigmoid() + weights[4] * app.sigmoid())
    rank = final.masked_fill(~selected, -1e4)
    winner = rank.argmax(-1)
    probability = (final / temperature).softmax(-1).gather(1, winner[:, None]).flatten()
    k_excess = ((probability * valid.sum(-1)).clamp_min(1e-6).log() / 5.5).clamp(0, 1)
    return fast, rank, selected, winner, k_excess


def replay_loss(current, previous, gold):
    """Protect the probability-derived acceptance feature, not the full gate."""
    fast, rank, selected, _, confidence = current
    _, _, _, old_winner, old_confidence = previous
    present = gold >= 0
    retained = present & (old_winner == gold)
    absent = ~present
    if not present.any() or not absent.any():
        raise ValueError('Both present and absent supervision required')
    shortlisted = present & selected.gather(1, gold.clamp_min(0)[:, None]).flatten()
    loss = F.cross_entropy(fast[present] / .15, gold[present])
    if shortlisted.any():
        loss = loss + F.cross_entropy(rank[shortlisted] / .15, gold[shortlisted])
    if retained.any():
        loss = loss + 4 * (old_confidence[retained] - confidence[retained]).relu().square().mean()
    # Do not reward a higher probability-derived confidence on gold-removed pools.
    return loss + 4 * (confidence[absent] - old_confidence[absent]).relu().square().mean()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ('base', 'bundle', 'kit', 'out', 'audit'):
        p.add_argument('--' + name, type=Path, required=True)
    p.add_argument('--steps', type=int, default=400)
    p.add_argument('--limit-per-pool', type=int, default=128)
    args = p.parse_args()
    if args.steps < 1 or args.out.exists() or args.audit.exists():
        raise ValueError('Invalid experiment or existing output')
    raw = {n: getattr(args, n).read_bytes() for n in ('base', 'bundle', 'kit')}
    spec, payload = decode(raw['base'])
    v = spec['v95']; gate = v['choice_gate']; weights = gate['rank_weights']
    topk = max(2, gate['rerank_top_k']); temperature = max(.05, gate['score_temp'])
    groups = make_groups(json.loads(raw['bundle']), json.loads(raw['kit']), args.limit_per_pool)
    rng = np.random.default_rng(SEED); torch.manual_seed(SEED); torch.set_num_threads(4)
    if not torch.cuda.is_available():
        raise RuntimeError('Offline CUDA training unavailable')
    device = torch.device('cuda')
    cache = args.bundle.resolve().parent
    vocab = cache / 'v9_5_sp_vocab_24576.json'; init = cache / 'v9_5_e5_subword_init.npz'
    aux = {f.name: sha(f.read_bytes()) for f in (vocab, init)}
    tok = v96.UnigramViterbiFast(vocab)
    net, _, _ = v98.load_alrsr1_into_net(args.base, np.load(init)['emb_24576'].astype(np.float32), device)
    net.eval()
    rows = groups['train'] + groups['holdout']
    texts = list(dict.fromkeys(s for r in rows for s in [r['query'], *r['candidates']]))
    lookup = {s: i for i, s in enumerate(texts)}
    enc = [tok.encode_wrapped(s) for s in texts]
    print('groups', {s: len(r) for s, r in groups.items()}, 'texts', len(texts), flush=True)
    with torch.no_grad():
        x, original, tv, mask = v98.precompute_stage1_cache(net, torch.tensor([e[0] for e in enc], device=device), torch.tensor([e[1] for e in enc]), batch_size=64)
        pooled, xa = [], []
        for start in range(0, len(x), 64):
            z = x[start:start+64].float(); m = mask[start:start+64]
            attn = net.attn_pool(z).squeeze(-1).masked_fill(~m, -1e4).softmax(-1).unsqueeze(-1)
            pooled.append((attn*z).sum(1)+net.cls_mix*z[:, 0, :])
            xa.append((net.xa_proj(z)*m.unsqueeze(-1)).half())
        pooled = torch.cat(pooled); xa = torch.cat(xa); del x
        parity = float((F.normalize(net.sent_proj(pooled), dim=-1)-original).abs().max())
        if parity > .01:
            raise ValueError('Frozen pooled representation mismatch')
        width = max(len(r['candidates']) for r in rows)
        # Cache each frozen pair once, including candidates outside the original shortlist.
        pairs = list(dict.fromkeys((lookup[r['query']], lookup[c]) for r in rows for c in r['candidates']))
        pair_ids = {pair: i for i, pair in enumerate(pairs)}; frozen = []
        for start in range(0, len(pairs), 32):
            pair = torch.tensor(pairs[start:start+32], device=device); q, c = pair.T
            m1, m2 = v96.maxsim_matrix(tv[q].float(), mask[q], tv[c].float(), mask[c])
            ch, app, _, _ = net.cross_attend_batch(xa[q].float(), mask[q], xa[c].float(), mask[c])
            frozen.append(torch.stack((weights[1]*m1+weights[2]*m2, ch, app), -1))
        frozen = torch.cat(frozen); del tv, xa, mask
        print('frozen pairs', len(pairs), flush=True)
        q = torch.tensor([lookup[r['query']] for r in rows], device=device)
        candidates = [torch.tensor([lookup[c] for c in r['candidates']], device=device) for r in rows]
        valid = torch.arange(width, device=device)[None, :] < torch.tensor([len(c) for c in candidates], device=device)[:, None]
        c = torch.stack([F.pad(cs, (0, width-len(cs))) for cs in candidates])
        pair_index = torch.stack([F.pad(torch.tensor([pair_ids[(lookup[r['query']], lookup[s])] for s in r['candidates']], device=device), (0, width-len(r['candidates']))) for r in rows])
        offset, cross, app = frozen[pair_index].unbind(-1)
        gold = torch.tensor([r['gold'] for r in rows], device=device)
    center = torch.tensor(v['v96']['sent_mean'], device=device)
    for param in net.parameters():
        param.requires_grad_(False)
    for param in net.sent_proj.parameters():
        param.requires_grad_(True)

    def infer(ids, reference=False):
        vec = original if reference else F.normalize(net.sent_proj(pooled), dim=-1)
        centered = F.normalize(vec-center, dim=-1)
        cos = (centered[q[ids], None]*centered[c[ids]]).sum(-1)
        return bounded_rank(cos, offset[ids], cross[ids], app[ids], valid[ids], weights, topk, temperature)

    all_ids = torch.arange(len(rows), device=device)
    with torch.no_grad():
        previous = infer(all_ids, reference=True)

    def summarize(result):
        _, _, selected, winner, confidence = result; out = {}
        for split, start, end in [('train', 0, len(groups['train'])), ('holdout', len(groups['train']), len(rows))]:
            for source in ('intent', 'kit', 'missing'):
                ids = torch.tensor([i for i in range(start, end) if rows[i]['source'] == source], device=device)
                out[split+':'+source] = dict(rows=len(ids), correct=int((winner[ids] == gold[ids]).sum()) if source != 'missing' else None,
                    gold_shortlisted=int(selected[ids].gather(1, gold[ids].clamp_min(0)[:, None]).sum()) if source != 'missing' else None,
                    mean_k_excess=float(confidence[ids].mean()))
        return out

    before = summarize(previous); print('before', before, flush=True)
    pools = {s: np.array([i for i, r in enumerate(groups['train']) if r['source'] == s]) for s in ('intent', 'kit', 'missing')}
    optimizer = torch.optim.AdamW(net.sent_proj.parameters(), lr=2e-4, weight_decay=0.)
    for step in range(args.steps):
        ids = torch.tensor(np.concatenate([rng.choice(pool, 16, replace=len(pool)<16) for pool in pools.values()]), device=device)
        current = infer(ids); old = tuple(x[ids] for x in previous)
        replay_ids = torch.unique(torch.cat((q[ids], c[ids][valid[ids]])))
        anchor = (F.normalize(net.sent_proj(pooled[replay_ids]), dim=-1)-original[replay_ids]).square().sum(-1).mean()
        loss = replay_loss(current, old, gold[ids])+4*anchor
        optimizer.zero_grad(); loss.backward(); torch.nn.utils.clip_grad_norm_(net.sent_proj.parameters(), 1., error_if_nonfinite=True); optimizer.step()
        if (step+1)%100 == 0 or step+1 == args.steps:
            print('step', step+1, 'loss', float(loss.detach()), flush=True)
    with torch.no_grad():
        v['sent_proj'] = v96.qmat_dict(net.sent_proj.weight.detach().cpu().numpy())
        v['sent_bias'] = net.sent_proj.bias.detach().cpu().tolist()
        net.sent_proj.weight.copy_(torch.from_numpy(v98._dequant_qmat(v['sent_proj'])).to(device))
        after = summarize(infer(all_ids))
    donor = encode(spec, payload); artifact = compose(raw['base'], donor)
    if any(sha(getattr(args, n).read_bytes()) != sha(b) for n, b in raw.items()) or any(sha(f.read_bytes()) != aux[f.name] for f in (vocab, init)):
        raise ValueError('Inputs changed during experiment')
    with args.out.open('xb') as f:
        f.write(artifact)
    report = dict(development_only=True, formal_qualification=False, promotion_eligible=False,
        input_sha256={n: sha(b) for n,b in raw.items()}, auxiliary_sha256=aux,
        trainer_sha256=sha(Path(__file__).read_bytes()), inventory_sha256=fingerprint(groups),
        candidate_sha256=sha(artifact), candidate_bytes=len(artifact), steps=args.steps,
        seed=SEED, limit_per_pool=args.limit_per_pool, frozen_pairs=len(pairs), pooled_cache_max_abs_error=parity,
        before=before, after_quantized=after, limitations=[
            'Torch surrogate omits structural negation penalties; exact Rust ranking and acceptance must be evaluated separately.',
            'Replay protects only the probability-derived acceptance feature; other features can change with winner identity.',
            'Gold-removed intent groups are derived negatives, not independently reviewed OOD examples.',
            'Class and family holdouts are within legacy development data, not independent qualification.'])
    with args.audit.open('x', encoding='utf8') as f:
        json.dump(report, f, indent=2); f.write('\n')
    print('after', after, 'candidate', report['candidate_sha256'], flush=True)


if __name__ == '__main__':
    main()
