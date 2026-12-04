#!/usr/bin/env python3
"""U2.39 evidence: check the CR-029 contract files (04-lld/06-delta-v032-data.md §4, §5; txn §2, §4).

Files: contracts/openapi/paths/contacts.yaml, contracts/openapi/paths/outbound.yaml and
contracts/events/outbound.yaml.

Usage: python3 evidence/U2.39/check_contracts.py [repo_root]
Stdlib + PyYAML only. Prints one PASS/FAIL line per check and exits non-zero on any failure.
"""
import os
import re
import sys

import yaml

METHODS = {"get", "put", "post", "patch", "delete", "head", "options", "trace"}
CORE_REF = "../core-v1.yaml#"

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
OPENAPI = os.path.join(ROOT, "contracts", "openapi")
PATH_FILES = {
    "contacts": os.path.join(OPENAPI, "paths", "contacts.yaml"),
    "outbound": os.path.join(OPENAPI, "paths", "outbound.yaml"),
}
EVENTS_FILE = os.path.join(ROOT, "contracts", "events", "outbound.yaml")

WANT = {
    "contacts": {
        "/parties/{id}/contacts": {"get", "post", "patch", "delete"},
        "/parties/{id}/send-switch": {"patch"},
    },
    "outbound": {
        "/settings/products": {"get", "patch"},
        "/settings/payable-wording": {"get", "patch"},
        "/settings/lks-allowlist": {"get", "patch"},
        "/settings/outbox.trading_day_end": {"get", "patch"},
        "/settings/outbound-gate": {"get"},
        "/settings/outbound-gate/close": {"post"},
        "/settings/outbound-gate/open": {"post"},
        "/outbox/held": {"get"},
        "/outbox/held/{id}/release": {"post"},
        "/outbox/held/{id}/drop": {"post"},
    },
}
EVENTS = {
    "outbox.held",
    "outbox.expired",
    "outbox.released",
    "outbox.dropped",
    "outbound_gate.closed",
    "outbound_gate.opened",
    "party_send_switch.set",
    "lks_allowlist.changed",
}
HHMM = "^([01][0-9]|2[0-3]):[0-5][0-9]$"
RESULTS = []


def check(name, ok, detail=""):
    RESULTS.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + ("" if ok or not detail else ": " + detail))


def load(path):
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read()
        return text, yaml.safe_load(text)
    except (OSError, yaml.YAMLError) as e:
        return "", e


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


def body_schema(doc, op):
    return resolve(doc, op["requestBody"]["content"]["application/json"]["schema"])


_, CORE = load(os.path.join(OPENAPI, "core-v1.yaml"))
TEXT, DOCS = {}, {}
for name, path in PATH_FILES.items():
    TEXT[name], DOCS[name] = load(path)
EVENTS_TEXT, EVENTS_DOC = load(EVENTS_FILE)

# Parse.
for name in PATH_FILES:
    check("parse_paths_%s_yaml" % name, isinstance(DOCS[name], dict), str(DOCS[name]))
check("parse_events_outbound_yaml", isinstance(EVENTS_DOC, dict), str(EVENTS_DOC))
if not all(isinstance(d, dict) for d in list(DOCS.values()) + [EVENTS_DOC, CORE]):
    sys.exit(1)

# Header comment: two lines, says not yet referenced from core-v1.yaml.
for name in PATH_FILES:
    head = TEXT[name].splitlines()[:2]
    check(
        "header_%s" % name,
        len(head) == 2 and all(h.startswith("# ") for h in head) and "not yet referenced" in head[0]
        and "core-v1.yaml" in head[0] and head[1].startswith("# Source:"),
        str(head),
    )

# Exact path keys and methods.
for name, want in WANT.items():
    got = {p: {m for m in item if m in METHODS} for p, item in DOCS[name].items()}
    check("paths_and_methods_%s" % name, got == want, "got %s" % got)

# Path keys have no /v1 prefix and no bulk path or operation.
all_paths = [p for d in DOCS.values() for p in d]
check("no_v1_prefix", not [p for p in all_paths if p.startswith("/v1")], str(all_paths))
bulk = [p for p in all_paths if "bulk" in p.lower()]
bulk += [op.get("operationId", "") for d in DOCS.values() for _, _, op in operations(d)
         if "bulk" in op.get("operationId", "").lower()]
check("no_bulk_path_or_operation", not bulk, str(bulk))
held = [(p, m) for p, m, _ in operations(DOCS["outbound"]) if p.startswith("/outbox/held/") and "{id}" not in p]
check("held_actions_take_one_id", not held, str(held))
check("held_list_says_no_bulk", "bulk" in strings(DOCS["outbound"]["/outbox/held"]).lower())

# operationIds: present, camelCase, unique (also against core and the other path files), with a summary.
ids, bad = [], []
for name, doc in DOCS.items():
    for p, m, op in operations(doc):
        oid = op.get("operationId")
        ids.append(oid)
        if not (isinstance(oid, str) and re.match(r"^[a-z][a-zA-Z0-9]*$", oid) and op.get("summary")):
            bad.append("%s %s %s" % (name, m, p))
check("operation_ids_camel_case_with_summary", not bad, str(bad))
others = []
for fname in sorted(os.listdir(os.path.join(OPENAPI, "paths"))):
    if fname.endswith(".yaml") and fname[:-5] not in PATH_FILES:
        _, other = load(os.path.join(OPENAPI, "paths", fname))
        if isinstance(other, dict):
            others += [op.get("operationId") for _, _, op in operations(other)]
dups = sorted(set(i for i in ids if ids.count(i) > 1 or i in others))
check("operation_ids_unique", not dups, str(dups))

# Every $ref resolves against core-v1.yaml or the same file.
broken = []
for name, doc in DOCS.items():
    for node in walk(doc):
        if isinstance(node, dict) and "$ref" in node and resolve(doc, node) is None:
            broken.append("%s: %s" % (name, node["$ref"]))
check("all_refs_resolve", not broken, ", ".join(broken))

# contacts.yaml details.
c = DOCS["contacts"]
contacts = c["/parties/{id}/contacts"]
post = body_schema(c, contacts["post"])
check(
    "contacts_post_body",
    post.get("required") == ["number"] and {"number", "nickname", "source_msg_id"} <= set(post.get("properties", {})),
    str(post),
)


def has_contact_id(op):
    for p in op.get("parameters", []):
        p = resolve(c, p)
        if p and p.get("name") == "contact_id" and p.get("in") == "query" and p.get("required") is True:
            return True
    return False


check("contacts_patch_delete_contact_id", has_contact_id(contacts["patch"]) and has_contact_id(contacts["delete"]))
ctext = strings(contacts).lower()
check("contacts_text_unique_shared_no_switch", "(party_id, number)" in ctext and "shared" in ctext and "no switch" in ctext)
switch = c["/parties/{id}/send-switch"]["patch"]
sbody = body_schema(c, switch)
check(
    "send_switch_body_on_bool",
    sbody.get("required") == ["on"] and sbody["properties"]["on"].get("type") == "boolean",
    str(sbody),
)
sresp = resolve(c, switch["responses"]["200"]["content"]["application/json"]["schema"])
check("send_switch_response", set(sresp.get("required", [])) == {"party_id", "send_on", "version"}, str(sresp))
stext = strings(switch).lower()
check("send_switch_text_version_never_auto_on", "version" in stext and "never" in stext and "automatic" in stext)

# outbound.yaml details.
o = DOCS["outbound"]
tde = o["/settings/outbox.trading_day_end"]
patterns = [n.get("pattern") for n in walk(tde) if isinstance(n, dict) and "pattern" in n]
check("trading_day_end_pattern", len(patterns) >= 2 and all(p == HHMM for p in patterns), str(patterns))
check("trading_day_end_ist_default", "IST" in strings(tde) and "00:00" in strings(tde))
gate = resolve(o, o["/settings/outbound-gate"]["get"]["responses"]["200"]["content"]["application/json"]["schema"])
check(
    "outbound_gate_get_shape",
    set(gate.get("required", [])) == {"state", "gate_version"}
    and gate["properties"]["state"].get("enum") == ["OPEN", "CLOSED"]
    and gate["properties"]["gate_version"].get("type") == "integer",
    str(gate),
)
check("gate_close_bumps_gate_version", "gate_version" in strings(o["/settings/outbound-gate/close"]["post"]))
opn = o["/settings/outbound-gate/open"]["post"]
obody = body_schema(o, opn)
check(
    "gate_open_body",
    set(obody.get("required", [])) == {"confirm", "approval_text"}
    and obody["properties"]["confirm"].get("enum") == [True]
    and obody["properties"]["approval_text"].get("minLength") == 1,
    str(obody),
)


def problem_response(doc, resp, code, name):
    resp = resolve(doc, resp)
    schema = resp.get("content", {}).get("application/problem+json", {}).get("schema", {})
    return str(code) in strings(resp) and name in strings(resp) and schema.get("$ref", "").endswith("/schemas/Problem")


check("gate_open_400_2012", problem_response(o, opn["responses"].get("400", {}), 2012, "APPROVAL_REQUIRED"))
release = o["/outbox/held/{id}/release"]["post"]
check("release_409_2011", problem_response(o, release["responses"].get("409", {}), 2011, "GATE_STILL_CLOSED"))
check("allowlist_write_bumps_version", "allowlist_version" in strings(o["/settings/lks-allowlist"]["patch"]))
check("held_list_states", all(s in strings(o["/outbox/held"]) for s in ("HELD_GATED", "HELD_EXPIRED")))

# Error codes: 2011 and 2012 appear, 2013 never does.
alltext = TEXT["contacts"] + TEXT["outbound"]
check("codes_2011_2012_present", "2011" in alltext and "2012" in alltext)
check("code_2013_absent", "2013" not in alltext and "DEST_CLASS_UNKNOWN" not in alltext)

# events/outbound.yaml: exactly the eight actions, each fully described.
events = EVENTS_DOC.get("events")
actions = [e.get("action") for e in events] if isinstance(events, list) else []
check("events_exact_eight_actions", len(actions) == 8 and set(actions) == EVENTS, str(actions))
fields = {"action", "object_type", "object_id", "source", "after", "version", "when", "actor"}
bad = [e.get("action") for e in events or [] if not fields <= set(e)]
check("events_entries_complete", not bad, str(bad))
bad = [e.get("action") for e in events or [] if "authenticated" not in str(e.get("actor", ""))]
check("events_actor_authenticated", not bad, str(bad))
by = {e.get("action"): e for e in events or []}
srcs = {a: sorted(by[a].get("source", [])) for a in EVENTS if a in by}
want_src = {
    "outbox.held": ["system"],
    "outbox.expired": ["system"],
    "outbox.released": ["ui"],
    "outbox.dropped": ["ui"],
    "outbound_gate.closed": ["ui", "wa"],
    "outbound_gate.opened": ["ui", "wa"],
    "party_send_switch.set": ["ui"],
    "lks_allowlist.changed": ["ui"],
}
check("events_sources", srcs == want_src, str(srcs))
check(
    "events_after_fields",
    by.get("outbox.held") and {"state", "party_id", "dest_class", "held_at", "reason"} <= set(by["outbox.held"]["after"])
    and "approval_text" in by.get("outbound_gate.opened", {}).get("after", {})
    and {"send_on"} <= set(by.get("party_send_switch.set", {}).get("after", {}))
    and "before" in by.get("party_send_switch.set", {})
    and "allowlist_version" in by.get("lks_allowlist.changed", {}).get("after", {}),
)
check("events_header", EVENTS_TEXT.startswith("# ") and "event.schema.json" in EVENTS_TEXT and "CR-029" in EVENTS_TEXT)

sys.exit(0 if all(RESULTS) else 1)
