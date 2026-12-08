#!/usr/bin/env python3
"""Paired multi-record citation diagnostic; synthetic development only."""
import argparse
import hashlib
import json
import tempfile
from pathlib import Path

from v9_9_3_eval_decisions_research import run_scenario, research_binding, sha256_file


def inventory():
    for client, incompatible in [('571', True), ('672', False)]:
        positive = f'O acesso de Cliente {client} ocorreu de um dispositivo incompatível com o histórico'
        negative = f'O acesso de Cliente {client} não ocorreu de um dispositivo incompatível com o histórico'
        fact = (f'O acesso foi realizado de um dispositivo nunca visto e incompatível com o histórico de Cliente {client}.'
                if incompatible else f'O acesso foi realizado do dispositivo habitual de Cliente {client}, já registrado anteriormente.')
        evidence = [{'id': f'context-{i}', 'excerpt': f'O acesso de Cliente {i} ocorreu de um dispositivo incompatível com o histórico.'} for i in ('123', '234', '345')]
        evidence.append({'id': 'proof', 'excerpt': fact})
        yield {'id': client, 'request': {'profile': 'balanced', 'reference_time': '2026-12-02T00:00:00Z', 'evidence': evidence, 'questions': {'choice': {'type': 'choice', 'criteria': {'low': negative, 'high': positive}}, 'score': {'type': 'score', 'criteria': [negative, positive]}}}, 'gold': {'choice': 'high' if incompatible else 'low', 'score': int(incompatible)}}


def evaluate(binary, candidate, cases):
    binary_sha, candidate_sha = sha256_file(binary), sha256_file(candidate)
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'request.json'
        for case in cases:
            req = case['request']
            path.write_text(json.dumps(req, ensure_ascii=False), encoding='utf-8')
            result = run_scenario(binary, {'id': case['id'], 'path': path}, candidate)
            if not result['ok']:
                raise RuntimeError(result)
            response = result['response']
            bound, reasons = research_binding(response, candidate_sha, req['questions'])
            if not bound:
                raise ValueError(reasons)
            sources = {e['id']: e['excerpt'] for e in req['evidence']}
            for qid, expected in case['gold'].items():
                answer = response['answers'][qid]
                citations = list(answer.get('citations') or []) + list(answer.get('contradicting_citations') or [])
                def grounded(c):
                    source = sources.get(c['evidence_id'])
                    return bool(source and c['matched_excerpt'] and c['matched_excerpt'] in source and c['sha256'] == hashlib.sha256(source.encode()).hexdigest())
                correct = answer['status'] == 'resolved' and answer['answer'] == expected
                rows.append({'id': f"{case['id']}/{qid}", 'correct': correct, 'answer': answer['answer'], 'citations': citations, 'grounded': sum(grounded(c) for c in citations), 'polarity': sum(c['polarity'] == ('supporting' if c['evidence_id'] == 'proof' else 'contextual') for c in citations), 'decisive': any(c['evidence_id'] == 'proof' and c['polarity'] == 'supporting' for c in citations), 'unauthorized': answer['action_authorized']})
    if sha256_file(binary) != binary_sha or sha256_file(candidate) != candidate_sha:
        raise ValueError('Artifact changed')
    return {'binary_sha256': binary_sha, 'candidate_sha256': candidate_sha, 'rows': rows, 'summary': {'correct': sum(r['correct'] for r in rows), 'questions': len(rows), 'citations': sum(len(r['citations']) for r in rows), 'grounded': sum(r['grounded'] for r in rows), 'correct_polarity': sum(r['polarity'] for r in rows), 'decisive': sum(r['decisive'] for r in rows), 'unauthorized': sum(r['unauthorized'] for r in rows)}}


def main(inventory_builder=inventory, description=__doc__):
    parser = argparse.ArgumentParser(description=description)
    for name in ('before', 'after', 'candidate', 'output'):
        parser.add_argument('--' + name, required=True, type=Path)
    args = parser.parse_args()
    if args.output.exists():
        raise ValueError('Refusing overwrite')
    cases = list(inventory_builder())
    before, after = [evaluate(binary.resolve(), args.candidate.resolve(), cases) for binary in (args.before, args.after)]
    if before['candidate_sha256'] != after['candidate_sha256']:
        raise ValueError('Candidate mismatch')
    report = {'development_only': True, 'formal_qualification': False, 'inventory': cases, 'before': before, 'after': after}
    with args.output.open('x', encoding='utf-8') as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
        stream.write('\n')
    print(json.dumps({'before': before['summary'], 'after': after['summary']}, indent=2))


if __name__ == '__main__':
    main()
