#!/usr/bin/env python3
"""U2.50 evidence: check the CR-032 paths and events files.

Files: contracts/openapi/paths/invoice.yaml, contracts/openapi/paths/query_escalate.yaml,
contracts/events/invoice.yaml and contracts/events/query_escalate.yaml.

Usage: python3 evidence/U2.50/check_openapi.py [repo_root]
Stdlib + PyYAML only. Prints one PASS/FAIL line per check and exits non-zero on any failure.
Sources: 04-lld/09-delta-v048-api.md §1-2; 04-lld/00-error-codes-2.md (2019-2025).
"""
import glob
import os
import re
import sys

import yaml

METHODS = {"get", "put", "post", "patch", "delete", "head", "options", "trace"}
WRITES = {"put", "post", "patch", "delete"}
CORE_REF = "../core-v1.yaml#"
PATHS = {
    "invoice.yaml": {
        "/invoices": {"post": ("ingestInvoice", {2019, 2020})},
        "/invoices/{id}/current": {"post": ("setInvoiceCurrent", {2019, 2020})},
        "/invoices/{id}/bind-prompt": {"post": ("createInvoiceBindPrompt", set())},
        "/invoices/confirm": {"post": ("confirmInvoiceSupersede", {2019, 2023})},
        "/wa/invoices/confirm": {"post": ("confirmInvoiceSupersedeWa", {2019, 2023, 2025})},
    },
    "query_escalate.yaml": {
        "/asks/{id}/escalate": {"post": ("escalateAsk", {2021})},
        "/banners": {"get": ("listBanners", set())},
        "/dest-jid/{jid}": {"put": ("putDestJid", {2022})},
    },
}
CR032_CODES = set(range(2019, 2026))
WRITE_PARAMS = {CORE_REF + "/components/parameters/" + p for p in ("IdempotencyKey", "XSource", "XActor")}
WRITE_SECURITY = [{"bridgeBearer": []}, {}]
INVOICE_ACTIONS = {"invoice.received", "invoice.current", "invoice.superseded", "invoice.adjust",
                   "invoice.bind_prompt"}
QE_ACTIONS = {"ask.escalated", "banner.created", "query_escalate.claimed", "query_escalate.done",
              "query_escalate.unknown", "query_escalate.held", "query_escalate.failed_presend", "dest_jid.write"}
CARRIES = {
    "invoice.adjust": {"old_invoice_id", "new_invoice_id", "adjust_id"},
    "ask.escalated": {"actor"},
    "banner.created": {"actor"},
    "dest_jid.write": {"jid", "class", "allowlist_version", "actor"},
}

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
OPENAPI = os.path.join(ROOT, "contracts", "openapi")
RESULTS = []


def check(name, ok, detail=""):
    RESULTS.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + ("" if ok or not detail else ": " + detail))


def load(path):
    try:
        with open(path, encoding="utf-8") as f:
            return yaml.safe_load(f), None
    except (OSError, yaml.YAMLError) as e:
        return None, str(e).splitlines()[0]


def read_text(path):
    try:
        with open(path, encoding="utf-8") as f:
            return f.read()
    except OSError:
        return ""


def unescape(token):
    return token.replace("~1", "/").replace("~0", "~")


def pointer(doc, ptr):
    node = doc
    for token in [unescape(t) for t in ptr.lstrip("/").split("/")] if ptr.strip("/") else []:
        if not isinstance(node, dict) or token not in node:
            return None
        node = node[token]
    return node


def walk(node):
    yield node
    if isinstance(node, dict):
        for v in node.values():
            yield from walk(v)
    elif isinstance(node, list):
        for v in node:
            yield from walk(v)


def operations(doc):
    for path, item in (doc or {}).items():
        if isinstance(item, dict):
            for method, op in item.items():
                if method in METHODS and isinstance(op, dict):
                    yield path, method, op


def resolve(doc, node):
    """The node itself, or what its $ref names (in core-v1.yaml or in `doc`)."""
    if isinstance(node, dict) and "$ref" in node:
        ref = node["$ref"]
        if ref.startswith(CORE_REF):
            return pointer(CORE, ref[len(CORE_REF):])
        if ref.startswith("#"):
            return pointer(doc, ref[1:])
        return None
    return node


def done():
    sys.exit(0 if RESULTS and all(RESULTS) else 1)


CORE, _ = load(os.path.join(OPENAPI, "core-v1.yaml"))
DOCS = {}
errors = []
for name in PATHS:
    doc, err = load(os.path.join(OPENAPI, "paths", name))
    DOCS[name] = doc
    if err or not isinstance(doc, dict):
        errors.append("%s: %s" % (name, err or "not a mapping"))
    elif set(doc) != set(PATHS[name]):
        errors.append("%s keys %s" % (name, sorted(doc)))
check("paths_files_parse", not errors, "; ".join(errors))
if errors or not isinstance(CORE, dict):
    done()

# Every $ref resolves against core-v1.yaml (../core-v1.yaml#/...) or the file itself (#/...).
broken = []
for name, doc in DOCS.items():
    for node in walk(doc):
        if isinstance(node, dict) and "$ref" in node and resolve(doc, node) is None:
            broken.append("%s %s" % (name, node["$ref"]))
check("refs_resolve", not broken, ", ".join(broken))

# operationIds: each new operation has the agreed id, and ids are unique across every paths/*.yaml.
ids, wrong = [], []
for path in sorted(glob.glob(os.path.join(OPENAPI, "paths", "*.yaml"))):
    doc, err = load(path)
    if isinstance(doc, dict):
        ids += [op.get("operationId") for _, _, op in operations(doc)]
for name, doc in DOCS.items():
    for path, method, op in operations(doc):
        want = PATHS[name].get(path, {}).get(method)
        if not want or op.get("operationId") != want[0]:
            wrong.append("%s %s %s" % (method, path, op.get("operationId")))
dups = sorted({i for i in ids if ids.count(i) > 1})
check("operation_ids_unique", not dups and not wrong and None not in ids,
      "dups %s; unexpected %s" % (dups, wrong))

# Codes: per operation the 2019-2025 set is exactly the api §1 one, inline as problem+json Problem with a
# '<http> / <num> <NAME>: ' description; every other code is listed in contracts/errors.toml.
known = {int(n) for n in re.findall(r"(?m)^num\s*=\s*(\d+)", read_text(os.path.join(ROOT, "contracts", "errors.toml")))}
bad = []
for name, doc in DOCS.items():
    for path, method, op in operations(doc):
        want = PATHS[name][path][method][1]
        got = set()
        for status, resp in (op.get("responses") or {}).items():
            inline = isinstance(resp, dict) and "$ref" not in resp
            resp = resolve(doc, resp)
            codes = set((resp or {}).get("x-error-codes", []))
            got |= codes & CR032_CODES
            for code in codes - CR032_CODES - known:
                bad.append("%s %s %s: %d unknown" % (method, path, status, code))
            if codes & CR032_CODES:
                schema = (resp.get("content") or {}).get("application/problem+json", {}).get("schema", {})
                if (not inline or schema.get("$ref") != CORE_REF + "/components/schemas/Problem"
                        or not all(re.search(r"%s / %d [A-Z_]+: " % (status, c), resp.get("description", ""))
                                   for c in codes & CR032_CODES)):
                    bad.append("%s %s %s: inline problem+json" % (method, path, status))
        if got != want:
            bad.append("%s %s: codes %s, want %s" % (method, path, sorted(got), sorted(want)))
check("error_codes_2019_2025", not bad, "; ".join(bad))

# Write operations: security [{bridgeBearer: []}, {}] and the Idempotency-Key, X-Source, X-Actor headers.
bad = []
for name, doc in DOCS.items():
    for path, method, op in operations(doc):
        if method not in WRITES:
            continue
        refs = {p.get("$ref") for p in op.get("parameters", []) if isinstance(p, dict)}
        if op.get("security") != WRITE_SECURITY or not WRITE_PARAMS <= refs:
            bad.append("%s %s" % (method, path))
check("write_ops_security", not bad, ", ".join(bad))

# No resend route (gates.md 08:50) and no /wa/outbox/{id}/... key (those stay in booking_post.yaml). "resend"
# is matched as a word start, so the required failed_presend action and gowa_presend_class do not count.
RESEND = re.compile(r"(?<![a-z])resend", re.I)
texts = [read_text(os.path.join(OPENAPI, "paths", n)) for n in PATHS]
texts.append(read_text(os.path.join(ROOT, "contracts", "events", "query_escalate.yaml")))
keys = [k for doc in DOCS.values() for k in doc]
check("no_resend_route",
      not any(RESEND.search(t) for t in texts) and not any(k.startswith("/wa/outbox/") for k in keys),
      str(keys))

# Events: both files parse, list the required actions, carry the required keys, and invoice.adjust has
# no money key.
bad = []
actions = {}
for name, want in (("invoice.yaml", INVOICE_ACTIONS), ("query_escalate.yaml", QE_ACTIONS)):
    doc, err = load(os.path.join(ROOT, "contracts", "events", name))
    audit = doc.get("audit") if isinstance(doc, dict) else None
    if err or not isinstance(audit, list):
        bad.append("%s: %s" % (name, err or "no audit list"))
        continue
    for e in audit:
        if not isinstance(e, dict) or not e.get("action") or not e.get("object_type") or not e.get("source") \
                or not e.get("meaning"):
            bad.append("%s: incomplete entry %s" % (name, e))
            continue
        actions[e["action"]] = e
    got = {e.get("action") for e in audit if isinstance(e, dict)}
    if not want <= got:
        bad.append("%s missing %s" % (name, sorted(want - got)))
    if any(RESEND.search(str(a)) for a in got):
        bad.append("%s has a resend action" % name)
for action, keys in CARRIES.items():
    e = actions.get(action) or {}
    carried = set(e.get("before") or []) | set(e.get("after") or [])
    if not keys <= carried:
        bad.append("%s carries %s" % (action, sorted(carried)))
money = [str(n) for n in walk(actions.get("invoice.adjust") or {})
         if isinstance(n, str) and ("paise" in n.lower() or "amount" in n.lower())]
money += [k for n in walk(actions.get("invoice.adjust") or {}) if isinstance(n, dict) for k in n
          if "paise" in k.lower() or "amount" in k.lower()]
if money:
    bad.append("invoice.adjust money keys %s" % money)
check("events_files", not bad, "; ".join(bad))
done()
