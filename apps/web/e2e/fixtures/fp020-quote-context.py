#!/usr/bin/env python3
"""Pinned entry point for the primary quote owner's legacy 200 bps context.

The public owner keeps all RPC, arithmetic, validation, signing, cleanup and
pipe-only raw-data handling. This consumer verifies and delegates unchanged.
"""
import hashlib
import importlib.util
from pathlib import Path
import sys


ROOT = Path(__file__).resolve().parents[4]
OWNER = ROOT / 'tools/fp003/quote_probe.py'
OWNER_SHA256 = '725444944c1868624cebf2307aaaa2c0d66440f618bb9effd6bfa8b6fc987091'
CONTEXT = 'const context=version=>({toleranceBps:200,build:'


def verify_owner(source):
    if hashlib.sha256(source).hexdigest() != OWNER_SHA256:
        raise ValueError('Public quote owner drift')


def verify_node_context(script):
    if script.count('const context=version=>') != 1 or script.count(CONTEXT) != 1:
        raise ValueError('Exactly one explicit legacy 200 bps context required')
    if script.count('toleranceBps:200') != 1:
        raise ValueError('Ambiguous legacy tolerance context')


def load_probe():
    verify_owner(OWNER.read_bytes())
    spec = importlib.util.spec_from_file_location('fp020_legacy_quote_probe', OWNER)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    verify_node_context(module.NODE_SCRIPT)
    return module


def main(argv=None):
    if list(sys.argv[1:] if argv is None else argv):
        print('FP020 quote context adapter refuses extra CLI arguments', file=sys.stderr)
        return 2
    try:
        return load_probe().main(['--localhost-only', '--json'])
    except (ValueError, OSError):
        print('FP020 quote context adapter refused source/context drift', file=sys.stderr)
        return 1


if __name__ == '__main__':
    sys.exit(main())
