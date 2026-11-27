#!/usr/bin/env python3
"""U1.102 (M33) checker for a site.toml and its secret files (NFR-23, NFR-13, NFR-6).

Usage: python3 -I -B check_site.py <site.toml> [<secrets-dir>]
Stdlib (tomllib) + jsonschema only. The schema (contracts/schemas/site.schema.json)
and the manifest (secret-files.toml) are found relative to this file; the role comes
from the site.toml `role` key. Reads no env vars, opens no file for writing and never
prints a secret: messages name the key or file only.

Checks run in order and stop at the first failure, which prints one line
`FAIL <code> <reason>` to stderr and exits with the code:
  2 usage, 3 input missing or unreadable, 4 TOML parse, 5 env-style config,
  6 inline secret, 7 schema violation, 8 bad secret path, 9 required secret file
  missing, 10 required secret file empty, 11 required secret file mode not 600.
Checks 9-11 run only when <secrets-dir> is given. Success prints `OK <site.toml>`.
"""
import json
import os
import re
import stat
import sys
import tomllib

from jsonschema import Draft202012Validator

HERE = os.path.dirname(os.path.abspath(__file__))
SCHEMA = os.path.join(HERE, "..", "..", "..", "contracts", "schemas", "site.schema.json")
MANIFEST = os.path.join(HERE, "secret-files.toml")

SECRET_WORDS = ("password", "token", "secret", "key")
ENV_REF = re.compile(r"\$[A-Z_][A-Z0-9_]*")
URL_CREDS = re.compile(r"://[^/@]*:[^/@]*@")
SECRET_PATH = re.compile(r"/run/secrets/([^/]+)")


class Fail(Exception):
    def __init__(self, code, reason):
        super().__init__(reason)
        self.code = code
        self.reason = reason


def walk(node, path=""):
    """Yield (dotted path, key, value) for every key at any depth."""
    if isinstance(node, dict):
        for k, v in node.items():
            p = f"{path}.{k}" if path else k
            yield p, k, v
            yield from walk(v, p)
    elif isinstance(node, list):
        for i, v in enumerate(node):
            yield from walk(v, f"{path}[{i}]")


def strings(node, path=""):
    """Yield (path, value) for every string value at any depth."""
    if isinstance(node, str):
        yield path, node
    elif isinstance(node, dict):
        for k, v in node.items():
            yield from strings(v, f"{path}.{k}" if path else k)
    elif isinstance(node, list):
        for i, v in enumerate(node):
            yield from strings(v, f"{path}[{i}]")


def load_inputs(site_path, secrets_dir):
    if not os.path.isfile(site_path):
        raise Fail(3, f"site.toml not found: {site_path}")
    try:
        with open(site_path, "rb") as f:
            raw = f.read()
    except OSError:
        raise Fail(3, f"site.toml unreadable: {site_path}")
    try:
        with open(SCHEMA, encoding="utf-8") as f:
            schema = json.load(f)
    except (OSError, ValueError):
        raise Fail(3, f"schema missing or unreadable: {os.path.normpath(SCHEMA)}")
    try:
        with open(MANIFEST, "rb") as f:
            manifest = tomllib.load(f)["secret"]
    except (OSError, ValueError, KeyError):
        raise Fail(3, f"manifest missing or unreadable: {MANIFEST}")
    if secrets_dir is not None and not os.path.isdir(secrets_dir):
        raise Fail(3, f"secrets dir not found: {secrets_dir}")
    return raw, schema, manifest


def parse(raw, site_path):
    try:
        return tomllib.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, tomllib.TOMLDecodeError):
        raise Fail(4, f"TOML does not parse: {site_path}")


def check_env(site):
    for path, key, _ in walk(site):
        if key.lower().startswith("env"):
            raise Fail(5, f"env-style key {path}")
    for path, value in strings(site):
        if "${" in value or ENV_REF.search(value):
            raise Fail(5, f"env-style reference in value of {path}")


def check_inline_secrets(site):
    for path, key, value in walk(site):
        low = key.lower()
        if any(w in low for w in SECRET_WORDS) and not low.endswith("_file"):
            raise Fail(6, f"inline secret key {path} (use a *_file path)")
        if low.endswith("url") and isinstance(value, str) and URL_CREDS.search(value):
            raise Fail(6, f"credentials in URL {path}")


def check_schema(site, schema):
    errors = sorted(Draft202012Validator(schema).iter_errors(site), key=lambda e: [str(p) for p in e.path])
    if errors:
        e = errors[0]
        where = ".".join(str(p) for p in e.path) or "<root>"
        if e.validator in ("additionalProperties", "required"):
            # These messages name keys only, never values.
            detail = e.message
        else:
            detail = f"fails '{e.validator}'"
        raise Fail(7, f"schema violation at {where}: {detail}")


def check_secret_paths(site, names):
    for path, key, value in walk(site):
        if not key.endswith("_file"):
            continue
        m = SECRET_PATH.fullmatch(value) if isinstance(value, str) else None
        if not m:
            raise Fail(8, f"{path} is not /run/secrets/<name>")
        if m.group(1) not in names:
            raise Fail(8, f"{path} names a secret not in secret-files.toml")


def check_secret_files(role, manifest, secrets_dir):
    required = [s["name"] for s in manifest if role in s["roles"]]
    for name in required:
        if not os.path.isfile(os.path.join(secrets_dir, name)):
            raise Fail(9, f"secret file missing for role {role}: {name}")
    for name in required:
        try:
            with open(os.path.join(secrets_dir, name), "rb") as f:
                empty = not f.read().strip()
        except OSError:
            raise Fail(3, f"secret file unreadable: {name}")
        if empty:
            raise Fail(10, f"secret file empty: {name}")
    for name in required:
        mode = stat.S_IMODE(os.stat(os.path.join(secrets_dir, name)).st_mode)
        if mode != 0o600:
            raise Fail(11, f"secret file mode {mode:o}, want 600: {name}")


def main(argv):
    if len(argv) not in (2, 3):
        raise Fail(2, "usage: check_site.py <site.toml> [<secrets-dir>]")
    site_path = argv[1]
    secrets_dir = argv[2] if len(argv) == 3 else None
    raw, schema, manifest = load_inputs(site_path, secrets_dir)
    site = parse(raw, site_path)
    check_env(site)
    check_inline_secrets(site)
    check_schema(site, schema)
    check_secret_paths(site, {s["name"] for s in manifest})
    if secrets_dir is not None:
        check_secret_files(site["role"], manifest, secrets_dir)
    print(f"OK {site_path}")


if __name__ == "__main__":
    try:
        main(sys.argv)
    except Fail as e:
        print(f"FAIL {e.code} {e.reason}", file=sys.stderr)
        sys.exit(e.code)
