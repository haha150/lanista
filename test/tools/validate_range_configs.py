#!/usr/bin/env python3
"""L0: validate range configs against the server's JSON schema.

Validates every test fixture (test/fixtures/ranges/*.yml) plus the shipped example. Fixtures whose
name starts with "invalid-" must FAIL validation (negative tests for schema rules).
"""
import glob
import json
import os
import sys

import jsonschema
import yaml

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCHEMA = os.path.join(ROOT, "lanista-server/ansible/user-files/range-config.jsonschema")


def main() -> int:
    with open(SCHEMA) as f:
        schema = json.load(f)
    validator_cls = jsonschema.validators.validator_for(schema)
    validator_cls.check_schema(schema)
    validator = validator_cls(schema)

    files = sorted(glob.glob(os.path.join(ROOT, "test/fixtures/ranges/*.yml")))
    files += sorted(glob.glob(os.path.join(ROOT, "source/blueprints/*/range-config.yml")))
    files.append(os.path.join(ROOT, "lanista-server/ansible/user-files/range-config.example.yml"))
    failures = 0
    for path in files:
        with open(path) as f:
            doc = yaml.safe_load(f)
        errors = sorted(validator.iter_errors(doc), key=lambda e: list(e.path))
        expect_invalid = os.path.basename(path).startswith("invalid-")
        rel = os.path.relpath(path, ROOT)
        if expect_invalid and not errors:
            print(f"FAIL {rel}: expected schema errors, got none")
            failures += 1
        elif not expect_invalid and errors:
            print(f"FAIL {rel}:")
            for e in errors:
                print(f"    at {'/'.join(map(str, e.path)) or '<root>'}: {e.message}")
            failures += 1
        else:
            print(f"ok   {rel}{' (rejected as expected)' if expect_invalid else ''}")
    print(f"{len(files) - failures}/{len(files)} range configs passed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
