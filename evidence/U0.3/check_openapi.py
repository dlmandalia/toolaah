#!/usr/bin/env python3
"""U0.3 evidence: check contracts/openapi/paths/{wa,asks,settings,vaults,read,extract}.yaml.

Usage: python3 evidence/U0.3/check_openapi.py [repo_root]
Stdlib + PyYAML only. Prints one PASS/FAIL line per acceptance criterion (spec
criteria 1-12) and exits non-zero on any failure.
"""
import json
import os
import re
import subprocess
import sys

import yaml

FILES = ["wa", "asks", "settings", "vaults", "read", "extract"]
METHODS = {"get", "put", "post", "patch", "delete", "head", "options", "trace"}
CORE_REF = "../core-v1.yaml#"

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
OPENAPI = os.path.join(ROOT, "contracts", "openapi")
RESULTS = []


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


CORE = yaml.safe_load(read(os.path.join(OPENAPI, "core-v1.yaml")))
TEXT = {n: read(os.path.join(OPENAPI, "paths", n + ".yaml")) for n in FILES}
DOCS = {n: yaml.safe_load(TEXT[n]) for n in FILES}


def check(name, ok, detail=""):
    RESULTS.append(ok)
    print(("PASS " if ok else "FAIL ") + name + ("" if ok or not detail else ": " + detail))


def unescape(token):
    return token.replace("~1", "/").replace("~0", "~")


def pointer(doc, ptr):
    node = doc
    for token in [unescape(t) for t in ptr.lstrip("/").split("/")] if ptr.strip("/") else []:
        if not isinstance(node, dict) or token not in node:
            return None
        node = node[token]
    return node


def resolve(doc, node):
    """Follow a $ref (core or same file) once; return the target node or None."""
    if isinstance(node, dict) and "$ref" in node:
        ref = node["$ref"]
        if ref.startswith(CORE_REF):
            return pointer(CORE, ref[len(CORE_REF):])
        if ref.startswith("#"):
            return pointer(doc, ref[1:])
        return None
    return node


def walk(node):
    yield node
    if isinstance(node, dict):
        for v in node.values():
            yield from walk(v)
    elif isinstance(node, list):
        for v in node:
            yield from walk(v)


def strings(node):
    return " ".join(n for n in walk(node) if isinstance(n, str))


def operations(doc):
    for path, item in doc.items():
        for method, op in item.items():
            if method in METHODS:
                yield path, method, op


def params(doc, path, op):
    out = []
    for p in list(doc[path].get("parameters", [])) + list(op.get("parameters", [])):
        out.append(resolve(doc, p))
    return out


def header(doc, path, op, name):
    for p in params(doc, path, op):
        if p and p.get("in") == "header" and p.get("name") == name:
            return p
    return None


def codes(doc, node):
    """Error codes in a response: its text plus x-error-codes of a referenced core response."""
    found = set(int(c) for c in re.findall(r"\b([1-9]\d{3})\b", strings(node)))
    target = resolve(doc, node)
    if target is not node and isinstance(target, dict):
        found |= set(target.get("x-error-codes", []))
    found |= set(node.get("x-error-codes", [])) if isinstance(node, dict) else set()
    return found


def schema_of(doc, response):
    response = resolve(doc, response)
    return resolve(doc, response["content"]["application/json"]["schema"])


# 1 Parse (all six loaded above with yaml.safe_load).
check("1 parse", all(isinstance(DOCS[n], dict) for n in FILES))

# 2 Only the allowed files changed.
diff = subprocess.run(
    ["git", "diff", "--name-only", "origin/main...HEAD"], cwd=ROOT, capture_output=True, text=True, check=True
).stdout.split()
allowed = {"contracts/openapi/paths/%s.yaml" % n for n in FILES}
extra = [f for f in diff if f not in allowed and not f.startswith("evidence/U0.3/")]
check("2 only_allowed_files_changed", not extra and allowed <= set(diff), "extra=%s diff=%s" % (extra, diff))

# 3 Layout matches core; every $ref resolves.
want = {n: set() for n in FILES}
for item in CORE["paths"].values():
    m = re.match(r"^paths/(\w+)\.yaml#(.*)$", item["$ref"])
    if m and m.group(1) in want:
        want[m.group(1)].add(unescape(m.group(2).lstrip("/")))
bad = [n for n in FILES if set(DOCS[n]) != want[n]]
check("3 top_level_keys_equal_core_refs", not bad, "; ".join("%s: %s vs %s" % (n, sorted(DOCS[n]), sorted(want[n])) for n in bad))
broken = []
for n in FILES:
    for node in walk(DOCS[n]):
        if isinstance(node, dict) and "$ref" in node and resolve(DOCS[n], node) is None:
            broken.append("%s: %s" % (n, node["$ref"]))
check("3 all_refs_resolve", not broken, ", ".join(broken))

# 4 wa.yaml.
wa = DOCS["wa"]
inbound = wa["/wa/inbound"]["post"]
hdrs = [header(wa, "/wa/inbound", inbound, h) for h in ("X-Elapsed-Ms", "X-Budget-Ms")]
check("4 inbound_elapsed_budget_required", all(h and h.get("required") is True for h in hdrs))
s202 = inbound["responses"]["202"]["content"]["application/json"]["schema"]
check(
    "4 inbound_202_state_eyes",
    set(s202.get("required", [])) >= {"state", "eyes"} and s202["properties"]["eyes"]["type"] == "boolean",
)
check("4 inbound_responses", {"200", "202", "401", "503"} <= set(inbound["responses"]))
wa_codes = set()
for _, _, op in operations(wa):
    for r in op["responses"].values():
        wa_codes |= codes(wa, r)
check("4 inbound_codes_3004_3001_3006", {3004, 3001, 3006} <= wa_codes, str(sorted(wa_codes)))
text = strings(inbound)
missing = [t for t in ("62.85", "57.85", "45", "10 s", "250", "300") if t not in text]
check("4 inbound_timings_text", not missing, str(missing))
outbox = wa["/wa/outbox"]["get"]
wait = next(p for p in params(wa, "/wa/outbox", outbox) if p.get("name") == "wait_ms")
check(
    "4 outbox_wait_ms_25000_no_db",
    wait["schema"].get("maximum") == 25000 and "no db connection" in strings(wait).lower(),
)
page = schema_of(wa, outbox["responses"]["200"])
item = page["properties"]["items"]["items"]
check(
    "4 outbox_item_kind_id",
    item["properties"]["kind"]["enum"] == ["reply", "react", "file", "holding"]
    and item["properties"]["id"]["type"] == "integer",
)
ack = wa["/wa/outbox/{id}/ack"]["post"]
ack_body = ack["requestBody"]["content"]["application/json"]["schema"]
check("4 ack_required", set(ack_body["required"]) == {"gowa_msg_id", "sent_at", "t0", "t1", "t7"})
check(
    "4 wa_security_bridgeBearer",
    all(any("bridgeBearer" in s for s in op.get("security", [])) for _, _, op in operations(wa)),
)

# 5 extract.yaml.
ex = DOCS["extract"]
post = ex["/extract"].get("post")
req = post["requestBody"]["content"]["application/json"]["schema"]
ten = {"job", "prompt_ver", "schema_ver", "input", "ctx", "chain", "claim_key", "attempt_id", "cloud_window_ms", "local_deadline_ms"}
check("5 extract_request_ten_fields", set(req["required"]) == ten)
resp = schema_of(ex, post["responses"]["200"])
outcome = resp["properties"]["attempts"]["items"]["properties"]["outcome"]["enum"]
check(
    "5 extract_outcome_status_enums",
    outcome == ["ok", "timeout", "limit", "error", "invalid", "skipped", "busy", "fenced"]
    and resp["properties"]["status"]["enum"] == ["ok", "exhausted"],
)
etext = strings(post)
fence = re.search(r"highest `?attempt_id`? per `?claim_key`?", etext) and "fenced" in etext
missing = [t for t in ("5.45", "2.15", "doc_extract") if t not in etext]
check("5 extract_text_fence_window_local_doc", bool(fence) and not missing, str(missing))
check("5 extract_no_min_1_5", "min(1.5" not in TEXT["extract"])

# 6 AiChain.
chains = [n for n in walk(DOCS["settings"]) if isinstance(n, dict) and n.get("title") == "AiChain"]
settings_schema = json.loads(read(os.path.join(ROOT, "contracts", "schemas", "settings.schema.json")))
default = settings_schema["properties"]["ai.chain.wa_intent"]["default"]
check("6 ai_chain_default_matches_settings_schema", bool(chains) and all(c.get("default") == default for c in chains))
gpts = sorted(set(m for n in FILES for m in re.findall(r"gpt-[0-9a-z.-]+", TEXT[n])))
check("6 only_gpt_6_luna", gpts == ["gpt-6-luna"], str(gpts))
check("6 no_local_model_name", not any(re.search(r"qwen|llama|mistral", TEXT[n], re.I) for n in FILES))

# 7 Versioned writes.
patches = [(n, p, op) for n in FILES for p, m, op in operations(DOCS[n]) if m == "patch"]
bad = []
for n, p, op in patches:
    im = header(DOCS[n], p, op, "If-Match")
    if not (im and im.get("required") is True and {"409", "428"} <= set(op["responses"])):
        bad.append("%s %s" % (n, p))
check("7 patch_if_match_409_428", bool(patches) and not bad, str(bad))

# 8 Vaults.
collections = {"/vaults", "/issuers", "/templates"}
placed = {k: f for f in FILES for k in want[f] if k in collections}
check(
    "8 collections_in_core_files",
    set(placed) == collections and all(k in DOCS[f] and "get" in DOCS[f][k] and "post" in DOCS[f][k] for k, f in placed.items()),
    str(placed),
)
alltext = "".join(TEXT[n] for n in FILES)
check(
    "8 vault_examples",
    "Brinks India Private Limited, Ahmedabad" in alltext and "Brink's India Private Limited, Gift City" in alltext,
)
check("8 no_delivery_method_cfg", not re.search(r"delivery_method|method_cfg", alltext))

# 9 asks.yaml.
answer = DOCS["asks"]["/asks/{id}/answer"].get("post")
check("9 asks_answer_any_member", answer is not None and "any wa-group member" in strings(answer).lower())

# 10 read.yaml.
rd = DOCS["read"]
check("10 read_gets", all("get" in rd[p] for p in ("/dashboard", "/status", "/pending", "/events", "/healthz", "/readyz")))
readyz = rd["/readyz"]["get"]
check("10 readyz_503_3001", "503" in readyz["responses"] and 3001 in codes(rd, readyz["responses"]["503"]))
limits = [p for n in FILES for path, _, op in operations(DOCS[n]) for p in params(DOCS[n], path, op) if p.get("name") == "limit"]
check("10 limit_max_200", bool(limits) and all(p["schema"].get("maximum") == 200 for p in limits))

# 11 No login routes.
logins = [k for n in FILES for k in DOCS[n] if re.search(r"(?i)login|logout|password|session|signin|auth", k)]
check("11 no_login_routes", not logins, str(logins))

# 12 Auth.
empty = ["%s %s %s" % (n, p, m) for n in FILES for p, m, op in operations(DOCS[n]) if op.get("security") == []]
others = ["%s %s %s" % (n, p, m) for n in FILES if n != "wa" for p, m, op in operations(DOCS[n]) if "security" in op]
check("12 auth_bridge_only", not empty and not others, str(empty + others))

sys.exit(0 if all(RESULTS) else 1)
