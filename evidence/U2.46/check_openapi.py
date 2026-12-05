#!/usr/bin/env python3
"""U2.46 evidence: check contracts/openapi/paths/booking_post.yaml and contracts/events/booking_post.yaml.

Usage: python3 evidence/U2.46/check_openapi.py [repo_root]
Stdlib + PyYAML only. Prints one PASS/FAIL line per check and exits non-zero on any failure.
Sources: 04-lld/08-delta-v042-api.md §1-2; 08-delta-v042-table.md §2; 04-lld/00-error-codes-2.md.
"""
import os
import re
import sys

import yaml

METHODS = {"get", "put", "post", "patch", "delete", "head", "options", "trace"}
CORE_REF = "../core-v1.yaml#"
PATHS = {
    "/wa/outbox/{id}/fail",
    "/wa/outbox/{id}/unknown",
    "/booking-posts/held",
    "/booking-posts/{id}/resend",
    "/booking-posts/{id}/mark-sent",
    "/booking-posts/{id}/drop",
    "/booking-posts/{id}/events",
    "/booking-posts/alerts",
    "/booking-posts/digest",
}
NEW_CODES = {2014: "BOOKING_POST_STATE", 2016: "CLERK_SEEN_REQUIRED", 2017: "BOOKING_GUARD_TRIPPED",
             2018: "FAIL_NOT_PRESEND"}
SSE = {"PENDING_POST", "POSTED", "HELD_UNPOSTED", "SEND_UNKNOWN"}
AUDIT = {"intent", "retry", "ack_conflict", "new_ask", "posted", "send_unknown", "held", "resend", "mark_sent",
         "drop", "ack_replay"}

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
RESULTS = []


def check(name, ok, detail=""):
    RESULTS.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + ("" if ok or not detail else ": " + detail))


def load(*parts):
    path = os.path.join(ROOT, *parts)
    try:
        with open(path, encoding="utf-8") as f:
            return yaml.safe_load(f)
    except (OSError, yaml.YAMLError) as e:
        check("load " + "/".join(parts), False, str(e).splitlines()[0])
        return None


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
    for path, item in doc.items():
        for method, op in item.items():
            if method in METHODS:
                yield path, method, op


def done():
    sys.exit(0 if RESULTS and all(RESULTS) else 1)


CORE = load("contracts", "openapi", "core-v1.yaml")
DOC = load("contracts", "openapi", "paths", "booking_post.yaml")
EVENTS = load("contracts", "events", "booking_post.yaml")
if not isinstance(CORE, dict) or not isinstance(DOC, dict):
    done()

# Path keys: exactly the nine CR-030 routes, without /v1.
check("paths_are_the_nine_routes", set(DOC) == PATHS, "got %s" % sorted(DOC))

# Every operation has a unique operationId and responses.
ops = list(operations(DOC))
ids = [op.get("operationId") for _, _, op in ops]
check("every_operation_has_operation_id_and_responses",
      ops and all(ids) and all(op.get("responses") for _, _, op in ops), str(ids))
check("operation_ids_unique", len(ids) == len(set(ids)), str(ids))

# Every $ref points into ../core-v1.yaml and resolves there.
broken = []
for node in walk(DOC):
    if isinstance(node, dict) and "$ref" in node:
        ref = node["$ref"]
        if not ref.startswith(CORE_REF) or pointer(CORE, ref[len(CORE_REF):]) is None:
            broken.append(ref)
check("all_refs_resolve_into_core_v1", not broken, ", ".join(broken))

# New codes: each appears under x-error-codes, inline, in the '<HTTP> / <code> <NAME>: ...' form with
# an application/problem+json Problem body.
seen, bad = set(), []
for path, method, op in ops:
    for status, resp in op.get("responses", {}).items():
        codes = set(resp.get("x-error-codes", [])) if isinstance(resp, dict) else set()
        for code in codes & set(NEW_CODES):
            seen.add(code)
            desc = resp.get("description", "")
            schema = resp.get("content", {}).get("application/problem+json", {}).get("schema", {})
            if (not re.search(r"%s / %d %s: " % (status, code, NEW_CODES[code]), desc)
                    or schema.get("$ref") != CORE_REF + "/components/schemas/Problem"):
                bad.append("%s %s %s %d" % (method, path, status, code))
check("codes_2014_2016_2017_2018_in_x_error_codes", seen == set(NEW_CODES), "seen %s" % sorted(seen))
check("new_code_responses_inline_problem_json", not bad, ", ".join(bad))

# Objects with properties close additionalProperties, as in wa.yaml.
open_objects = [str(sorted(n["properties"])) for n in walk(DOC)
                if isinstance(n, dict) and n.get("type") == "object" and "properties" in n
                and n.get("additionalProperties") is not False]
check("objects_additional_properties_false", not open_objects, "; ".join(open_objects))

# Bridge routes carry bridgeBearer and Idempotency-Key.
bridge_ok = all(
    any("bridgeBearer" in s for s in op.get("security", []))
    and {"$ref": CORE_REF + "/components/parameters/IdempotencyKey"} in op.get("parameters", [])
    for path, _, op in ops if path.startswith("/wa/"))
check("bridge_routes_bridge_bearer_and_idempotency_key", bridge_ok)

# Events file: the four SSE names and the FR-2 audit actions.
if not isinstance(EVENTS, dict):
    done()
sse = EVENTS.get("sse") or {}
names = {e.get("name") for e in sse.get("events", [])}
check("events_sse_four_names", names == SSE, "got %s" % sorted(n for n in names if n))
shape = all(set((e.get("data") or {}).get("required", [])) == {"id", "state", "version", "at"}
            for e in sse.get("events", []))
check("events_sse_data_id_state_version_at", shape)
audit = EVENTS.get("audit") or []
actions = [a.get("action", "") for a in audit]
check("events_audit_actions_start_booking_post", actions and all(a.startswith("booking_post.") for a in actions),
      str(actions))
check("events_audit_action_set", {a.split(".", 1)[-1] for a in actions} == AUDIT and len(actions) == len(AUDIT),
      str(actions))
check("events_audit_object_type_and_source",
      all(a.get("object_type") == "booking_post" and set(a.get("source") or ["x"]) <= {"wa", "ui", "system"}
          for a in audit))
done()
