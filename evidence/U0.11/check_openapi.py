#!/usr/bin/env python3
"""U0.11 evidence: check the M00 OpenAPI contract against the issue's test names.

Usage: python3 evidence/U0.11/check_openapi.py [repo_root]
Stdlib + PyYAML only. Prints one PASS/FAIL line per check and exits non-zero on
any failure.
"""
import os
import sys

import yaml

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
API_DIR = os.path.join(ROOT, "contracts", "openapi")
CORE = os.path.join(API_DIR, "core-v1.yaml")
TRADES = os.path.join(API_DIR, "paths", "trades.yaml")
PARTIES = os.path.join(API_DIR, "paths", "parties.yaml")
UNAUTHORIZED_REF = "../core-v1.yaml#/components/responses/UNAUTHORIZED"
WRITE_SECURITY = [{"bridgeBearer": []}, {}]
WRITE_OPS = {
    TRADES: [
        ("/trades", "post", "createTrade"),
        ("/trades/{id}", "patch", "patchTrade"),
        ("/trades/{id}/fix", "post", "fixTrade"),
        ("/trades/{id}/cancel", "post", "cancelTrade"),
        ("/trades/{id}/side-fix", "post", "sideFixTrade"),
        ("/trades/{id}/premium", "post", "setTradePremium"),
    ],
    PARTIES: [
        ("/parties", "post", "createParty"),
        ("/parties/{id}", "patch", "patchParty"),
        ("/parties/{id}/aliases", "post", "addPartyAlias"),
        ("/parties/{id}/numbers", "post", "addPartyNumber"),
        ("/parties/{id}/gst-cos", "post", "addPartyGstCo"),
    ],
}
READ_OPS = [("/trades/{id}", "get", "getTrade"), ("/trades/{id}/events", "get", "streamTradeEvents")]
CLOSED_SCHEMAS = ["TradeCreate", "TradePatch", "PartyCreate"]
METHODS = {"get", "put", "post", "delete", "options", "head", "patch", "trace"}
RESULTS = []
DOCS = {}
SKIPPED = []


def load(path):
    path = os.path.normpath(path)
    if path not in DOCS:
        with open(path, encoding="utf-8") as f:
            DOCS[path] = yaml.safe_load(f)
    return DOCS[path]


def pointer(doc, ptr):
    """Resolve a JSON pointer ('' or '/a/b') in doc; raise KeyError if absent."""
    node = doc
    if ptr in ("", "/"):
        return node
    assert ptr.startswith("/"), "pointer %r does not start with /" % ptr
    for part in ptr[1:].split("/"):
        part = part.replace("~1", "/").replace("~0", "~")
        if isinstance(node, list):
            node = node[int(part)]
        elif isinstance(node, dict) and part in node:
            node = node[part]
        else:
            raise KeyError(part)
    return node


def resolve(ref, from_file):
    """Resolve a $ref relative to the referring file. Returns the target node."""
    target, _, frag = ref.partition("#")
    path = os.path.join(os.path.dirname(from_file), target) if target else from_file
    return pointer(load(path), frag)


def walk_refs(node, path=""):
    """Yield (path, ref) for every $ref in the tree."""
    if isinstance(node, dict):
        for k, v in node.items():
            if k == "$ref" and isinstance(v, str):
                yield path, v
            else:
                yield from walk_refs(v, path + "/" + str(k))
    elif isinstance(node, list):
        for i, v in enumerate(node):
            yield from walk_refs(v, path + "/" + str(i))


def operations(doc):
    for key, item in doc.items():
        if isinstance(item, dict):
            for method, op in item.items():
                if method in METHODS:
                    yield key, method, op


def access_section():
    desc = load(CORE)["info"]["description"]
    assert "\nAccess\n" in desc, "info.description has no Access section"
    section = desc.split("\nAccess\n", 1)[1]
    # The section ends at the next blank line (next heading), if any.
    return section.split("\n\n", 1)[0]


def check(name):
    def deco(fn):
        try:
            fn()
            RESULTS.append((name, None))
        except AssertionError as e:
            RESULTS.append((name, str(e) or "assertion failed"))
        except Exception as e:  # noqa: BLE001 - report any error as a FAIL line
            RESULTS.append((name, "%s: %s" % (type(e).__name__, e)))
        return fn
    return deco


def assert_rule_text(label, text):
    for word in ("X-Source: wa", "Bearer", "1005"):
        assert word in text, "%s does not mention %r" % (label, word)
    low = text.lower()
    assert "missing" in low, "%s does not cover a missing token" % label
    assert "wrong" in low, "%s does not cover a wrong token" % label


@check("wa_source_requires_bearer_documented")
def _():
    core = load(CORE)
    unauthorized = core["components"]["responses"]["UNAUTHORIZED"]
    for word in ("X-Source: wa", "1005"):
        assert word in unauthorized["description"], "UNAUTHORIZED description does not mention %r" % word
    assert unauthorized.get("x-error-codes") == [1005], "UNAUTHORIZED x-error-codes is not [1005]"
    for f, ops in WRITE_OPS.items():
        doc = load(f)
        for path, method, op_id in ops:
            op = doc[path][method]
            assert op.get("operationId") == op_id, "%s %s is not %s" % (method, path, op_id)
            assert op.get("security") == WRITE_SECURITY, "%s: security is %r" % (op_id, op.get("security"))
            r401 = op["responses"].get("401")
            assert r401 == {"$ref": UNAUTHORIZED_REF}, "%s: 401 is %r" % (op_id, r401)
            assert resolve(r401["$ref"], f) is unauthorized, "%s: 401 does not resolve to UNAUTHORIZED" % op_id
    assert_rule_text("Access section", access_section())
    assert_rule_text("bridgeBearer description", core["components"]["securitySchemes"]["bridgeBearer"]["description"])


@check("ui_source_has_no_token")
def _():
    core = load(CORE)
    top = core.get("security")
    assert not (top and any("bridgeBearer" in alt for alt in top)), "top-level security contains bridgeBearer"
    for f, ops in WRITE_OPS.items():
        doc = load(f)
        for path, method, op_id in ops:
            assert {} in (doc[path][method].get("security") or []), "%s: security has no {} alternative" % op_id
    enum = core["components"]["parameters"]["XSource"]["schema"].get("enum")
    assert enum == ["wa", "ui"], "XSource enum is %r" % enum
    lines = [ln for ln in access_section().splitlines() if "X-Source: ui" in ln]
    assert lines, "Access section does not mention X-Source: ui"
    assert any("no token" in ln for ln in lines), "Access section does not say X-Source: ui carries no token"
    trades = load(TRADES)
    for path, method, op_id in READ_OPS:
        op = trades[path][method]
        assert op.get("operationId") == op_id, "%s %s is not %s" % (method, path, op_id)
        assert "security" not in op, "%s has a security key" % op_id
    for f in (TRADES, PARTIES):
        allowed = {op_id for _, _, op_id in WRITE_OPS[f]}
        for path, method, op in operations(load(f)):
            if "security" in op:
                assert op.get("operationId") in allowed, "%s %s has security but is not a write op" % (method, path)


@check("all_refs_resolve")
def _():
    errors = []
    for f in (TRADES, PARTIES):
        for path, ref in walk_refs(load(f)):
            try:
                resolve(ref, f)
            except Exception as e:  # noqa: BLE001
                errors.append("%s%s: %s (%s)" % (os.path.basename(f), path, ref, e))
    core = load(CORE)
    for path, ref in walk_refs({k: v for k, v in core.items() if k != "paths"}):
        if ref.startswith("#"):
            try:
                resolve(ref, CORE)
            except Exception as e:  # noqa: BLE001
                errors.append("core-v1.yaml%s: %s (%s)" % (path, ref, e))
        else:
            errors.append("core-v1.yaml%s: %s is not an internal ref" % (path, ref))
    for key, item in core["paths"].items():
        ref = item["$ref"]
        target = os.path.join(API_DIR, ref.partition("#")[0])
        if os.path.normpath(target) not in (os.path.normpath(TRADES), os.path.normpath(PARTIES)) \
                and not os.path.exists(target):
            SKIPPED.append("%s -> %s" % (key, ref))
            continue
        try:
            resolve(ref, CORE)
        except Exception as e:  # noqa: BLE001
            errors.append("core-v1.yaml/paths%s: %s (%s)" % (key, ref, e))
    assert not errors, "; ".join(errors)


@check("request_schemas_closed")
def _():
    schemas = load(CORE)["components"]["schemas"]
    for name in CLOSED_SCHEMAS:
        assert schemas[name].get("additionalProperties") is False, "%s: additionalProperties is not false" % name


def main():
    failed = 0
    for name, err in RESULTS:
        if err is None:
            print("PASS %s" % name)
        else:
            failed += 1
            print("FAIL %s: %s" % (name, err))
    for s in SKIPPED:
        print("SKIP all_refs_resolve: %s (path file not created yet)" % s)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
