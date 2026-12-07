"""Bounded, lossless offline transport envelope for frozen research bundles.

ALRZPK01 is not a runtime model format. Restore the original ALRREL01 bytes
and validate the externally pinned original digest before loading the model.
"""
import argparse
import json
import re
import struct
import zlib
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_compact_vocabulary import unpack_bundle
from v9_9_3_assin2_rust_bundle import SECTION_LIMITS
from v9_9_3_verify_paired_benchmark import strict_json

MAGIC = b'ALRZPK01'
HEADER = 44
MAX_RAW = 152 + sum(SECTION_LIMITS)
MAX_PACKED = MAX_RAW + 65536 + HEADER
LEVELS = (1, 6, 9)
PRIOR = 'assin2-balanced-release-v1.json'
COMPACT = 'assin2-compact-vocab-v1.json'


def check_digest(data, expected):
    if not isinstance(expected, str) or not re.fullmatch(r'[0-9a-f]{64}', expected) or sha(data) != expected:
        raise ValueError('original bundle digest mismatch')


def read_bounded(path, limit):
    with path.open('rb') as stream:
        raw = stream.read(limit+1)
    if len(raw) > limit:
        raise ValueError('input size limit')
    return raw


def pack(raw, expected, level=9):
    if not 152 <= len(raw) <= MAX_RAW or type(level) is not int or level not in LEVELS:
        raise ValueError('invalid original size or compression level')
    check_digest(raw, expected)
    unpack_bundle(raw)
    packed = MAGIC+struct.pack('<I', len(raw))+bytes.fromhex(expected)+zlib.compress(raw, level)
    if len(packed) > MAX_PACKED:
        raise ValueError('transport size limit')
    return packed


def restore(packed, expected):
    if not HEADER < len(packed) <= MAX_PACKED or packed[:8] != MAGIC:
        raise ValueError('invalid transport envelope')
    length = struct.unpack_from('<I', packed, 8)[0]
    if not 152 <= length <= MAX_RAW or not isinstance(expected, str) or not re.fullmatch(r'[0-9a-f]{64}', expected) or packed[12:HEADER].hex() != expected:
        raise ValueError('invalid decoded length or pinned digest')
    decoder = zlib.decompressobj()
    try:
        raw = decoder.decompress(packed[HEADER:], length+1)
    except zlib.error as exc:
        raise ValueError('invalid compressed stream') from exc
    if len(raw) != length or not decoder.eof or decoder.unconsumed_tail or decoder.unused_data:
        raise ValueError('decoded length, truncation or trailing stream mismatch')
    check_digest(raw, expected)
    unpack_bundle(raw)
    return raw


def verify_report(raw, prior_raw, compact_raw):
    report, prior, compact = map(strict_json, (raw, prior_raw, compact_raw))
    fields = dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False, runtime_artifact=False,
                  transport_only=True, codec='zlib-deflate', envelope='ALRZPK01', header_bytes=HEADER, levels=list(LEVELS),
                  max_decoded_bytes=MAX_RAW, max_encoded_bytes=MAX_PACKED, prior_report_sha256=sha(prior_raw), compact_report_sha256=sha(compact_raw))
    for k, v in fields.items():
        if type(report.get(k)) is not type(v) or report[k] != v:
            raise ValueError('invalid field: '+k)
    if not isinstance(report.get('script_sha256'), str) or not re.fullmatch(r'[0-9a-f]{64}', report['script_sha256']):
        raise ValueError('script digest mismatch')
    if set(report['variants']) != {'int8', 'int16'}:
        raise ValueError('width mismatch')
    for width, variant in report['variants'].items():
        original = variant['original_bytes']; digest = variant['original_sha256']
        if digest != prior['variants'][width]['bundle_sha256'] or digest != compact['variants'][width]['compact_sha256'] or type(original) is not int or original != compact['variants'][width]['compact_bytes'] or not 152 <= original <= MAX_RAW or set(variant['levels']) != {str(x) for x in LEVELS}:
            raise ValueError('bundle inventory mismatch')
        for result in variant['levels'].values():
            encoded = result['encoded_bytes']
            if (type(encoded) is not int or not HEADER < encoded <= MAX_PACKED or result['restored_bytes'] != original
                    or result['restored_sha256'] != digest or result['exact_roundtrip'] is not True
                    or not isinstance(result.get('encoded_sha256'), str) or not re.fullmatch(r'[0-9a-f]{64}', result['encoded_sha256'])
                    or result['saved_bytes'] != original-encoded):
                raise ValueError('roundtrip inventory mismatch')
    return report['variants']


def run():
    prior_path = ROOT/'data/audit/v9/v9.9.3'/PRIOR
    compact_path = prior_path.with_name(COMPACT)
    prior_raw = prior_path.read_bytes(); prior = strict_json(prior_raw)
    compact_raw = compact_path.read_bytes()
    pins = {prior_path: sha(prior_raw), compact_path: sha(compact_raw), Path(__file__): sha(Path(__file__).read_bytes())}
    variants = {}
    for width in ('int8', 'int16'):
        path = ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel'
        raw = read_bounded(path, MAX_RAW); digest = prior['variants'][width]['bundle_sha256']; pins[path] = sha(raw)
        check_digest(raw, digest)
        results = {}
        for level in LEVELS:
            packed = pack(raw, digest, level); restored = restore(packed, digest)
            if restored != raw:
                raise ValueError('roundtrip mismatch')
            results[str(level)] = dict(encoded_bytes=len(packed), encoded_sha256=sha(packed), restored_bytes=len(restored), restored_sha256=sha(restored),
                                       exact_roundtrip=True, saved_bytes=len(raw)-len(packed))
        variants[width] = dict(original_bytes=len(raw), original_sha256=digest, levels=results)
    if any(sha(p.read_bytes()) != h for p, h in pins.items()):
        raise ValueError('source drift')
    return dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False, runtime_artifact=False,
                transport_only=True, codec='zlib-deflate', envelope='ALRZPK01', header_bytes=HEADER, levels=LEVELS, max_decoded_bytes=MAX_RAW,
                max_encoded_bytes=MAX_PACKED, prior_report_sha256=pins[prior_path], compact_report_sha256=pins[compact_path], script_sha256=pins[Path(__file__)], zlib_version=zlib.ZLIB_RUNTIME_VERSION,
                variants=variants, scope='offline transport size only; original bytes restored before inference; no resident memory or load latency claim')


def write_new(path, raw):
    with path.open('xb') as stream:
        stream.write(raw)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    for command in ('pack', 'restore'):
        p = sub.add_parser(command); p.add_argument('--input', type=Path, required=True); p.add_argument('--out', type=Path, required=True); p.add_argument('--original-sha256', required=True)
        if command == 'pack': p.add_argument('--level', type=int, choices=LEVELS, default=9)
    p = sub.add_parser('report'); p.add_argument('--out', type=Path, required=True)
    p = sub.add_parser('verify'); p.add_argument('--report', type=Path, required=True)
    args = parser.parse_args()
    if args.command == 'pack':
        write_new(args.out, pack(read_bounded(args.input, MAX_RAW), args.original_sha256, args.level))
    elif args.command == 'restore':
        write_new(args.out, restore(read_bounded(args.input, MAX_PACKED), args.original_sha256))
    else:
        audit = ROOT/'data/audit/v9/v9.9.3'
        prior, compact = [(audit/n).read_bytes() for n in (PRIOR, COMPACT)]
        if args.command == 'report':
            raw = (json.dumps(run(), sort_keys=True, indent=2, allow_nan=False)+'\n').encode('utf8')
            print(json.dumps(verify_report(raw, prior, compact))); write_new(args.out, raw)
        else:
            print(json.dumps(verify_report(args.report.read_bytes(), prior, compact)))
