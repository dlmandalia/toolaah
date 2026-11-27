#!/usr/bin/env python3
"""U0.2 evidence: check contracts/openapi/paths/{stock,alloc,docs,do,delivery,recon}.yaml
against the issue's test names.

Usage: python3 evidence/U0.2/check_openapi.py [repo_root]
Stdlib + PyYAML only. Prints one PASS/FAIL line per check and exits non-zero on
any failure.
"""
import os
import subprocess
import sys
import tomllib

import yaml

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
OPENAPI = os.path.join(ROOT, "contracts", "openapi")
PATHS_DIR = os.path.join(OPENAPI, "paths")
CORE = os.path.join(OPENAPI, "core-v1.yaml")
FILES = {
    "stock": ["/receipts", "/bars/{id}", "/bars/{id}/same-distinct"],
    "alloc": ["/allotments/run", "/allotments/manual", "/allotments/impact"],
    "docs": ["/docs/{id}/v/{n}/file"],
    "do": ["/dos", "/dos/{id}/approve"],
    "delivery": ["/deliveries"],
    "recon": ["/recon/eod"],
}
METHODS = {"get", "put", "post", "delete", "options", "head", "patch", "trace"}
WRITE_HEADERS = ["IdempotencyKey", "XSource", "XActor", "XMsgId", "XParse", "XElapsedMs", "XBudgetMs"]
PARAM_REF = "../core-v1.yaml#/components/parameters/"
RESP_REF = "../core-v1.yaml#/components/responses/"
# (file, path, method) -> success statuses (requirement 7).
SUCCESS = {
    ("stock", "/receipts", "post"): ["200"],
    ("stock", "/bars/{id}", "patch"): ["200"],
    ("stock", "/bars/{id}/same-distinct", "post"): ["200"],
    ("alloc", "/allotments/run", "post"): ["200", "202"],
    ("alloc", "/allotments/manual", "post"): ["200", "202"],
    ("alloc", "/allotments/impact", "get"): ["200"],
    ("docs", "/docs/{id}/v/{n}/file", "get"): ["200"],
    ("do", "/dos", "post"): ["201", "200"],
    ("do", "/dos/{id}/approve", "post"): ["200"],
    ("delivery", "/deliveries", "post"): ["200"],
    ("recon", "/recon/eod", "post"): ["200"],
}
# code -> (status, [operations]) from requirement 7.
CODE_OPS = {
    2003: ("409", [("stock", "/receipts", "post"), ("stock", "/bars/{id}", "patch"),
                   ("stock", "/bars/{id}/same-distinct", "post"), ("alloc", "/allotments/run", "post"),
                   ("alloc", "/allotments/manual", "post")]),
    2004: ("422", [("stock", "/receipts", "post"), ("stock", "/bars/{id}", "patch"),
                   ("stock", "/bars/{id}/same-distinct", "post"), ("alloc", "/allotments/run", "post"),
                   ("alloc", "/allotments/manual", "post")]),
    2006: ("422", [("do", "/dos", "post"), ("do", "/dos/{id}/approve", "post")]),
    2007: ("409", [("do", "/dos", "post"), ("do", "/dos/{id}/approve", "post")]),
    1004: ("413", [("alloc", "/allotments/manual", "post")]),
}
CACHE = {}
RESULTS = []


def load_file(path):
    path = os.path.normpath(path)
    if path not in CACHE:
        with open(path, encoding="utf-8") as f:
            CACHE[path] = yaml.safe_load(f.read())
    return CACHE[path]


def doc(name):
    return load_file(os.path.join(PATHS_DIR, name + ".yaml"))


def resolve(ref, base_file):
    """Resolve a relative-file + JSON-pointer $ref. Returns (node, file)."""
    file_part, _, pointer = ref.partition("#")
    target = os.path.normpath(os.path.join(os.path.dirname(base_file), file_part)) if file_part else base_file
    node = load_file(target)
    if pointer:
        assert pointer.startswith("/"), "%s: pointer must start with /" % ref
        for tok in pointer[1:].split("/"):
            tok = tok.replace("~1", "/").replace("~0", "~")
            assert isinstance(node, dict) and tok in node, "%s (from %s): %r not found" % (ref, base_file, tok)
            node = node[tok]
    return node, target


def deref(node, base_file):
    while isinstance(node, dict) and "$ref" in node:
        node, base_file = resolve(node["$ref"], base_file)
    return node, base_file


def walk(node, path=""):
    if isinstance(node, dict):
        yield path, node
        for k, v in node.items():
            yield from walk(v, path + "/" + str(k))
    elif isinstance(node, list):
        for i, v in enumerate(node):
            yield from walk(v, path + "/" + str(i))


def operations(name):
    for path, item in doc(name).items():
        for method, op in item.items():
            if method in METHODS:
                yield path, method, op


def op(name, path, method):
    item = doc(name).get(path)
    assert isinstance(item, dict), "%s.yaml: path %s missing" % (name, path)
    o = item.get(method)
    assert isinstance(o, dict), "%s.yaml: %s %s missing" % (name, method.upper(), path)
    return o


def param_refs(o):
    return [p.get("$ref", "") for p in o.get("parameters", [])]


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


def check_ops(keys):
    """Each operation exists with its success statuses; writes have the write headers."""
    for key in keys:
        name, path, method = key
        o = op(name, path, method)
        label = "%s %s" % (method.upper(), path)
        assert o.get("operationId") and o.get("summary"), "%s: operationId/summary missing" % label
        responses = o.get("responses", {})
        for status in SUCCESS[key]:
            assert status in responses, "%s: no %s" % (label, status)
        refs = param_refs(o)
        if method in ("post", "patch"):
            want = [PARAM_REF + h for h in WRITE_HEADERS]
            if key == ("stock", "/bars/{id}", "patch"):
                want.insert(1, PARAM_REF + "IfMatch")
            assert refs[: len(want)] == want, "%s: write headers are %s" % (label, refs)
            r200 = responses.get("200", {})
            hdrs = r200.get("headers", {})
            assert hdrs.get("Idempotent-Replay", {}).get("$ref") == "../core-v1.yaml#/components/headers/IdempotentReplay", \
                "%s: 200 lacks Idempotent-Replay" % label
            assert hdrs.get("ETag", {}).get("$ref") == "../core-v1.yaml#/components/headers/ETag", \
                "%s: 200 lacks ETag" % label
            assert "replay" in r200.get("description", "").lower(), "%s: 200 description lacks replay" % label
            assert "202" in responses, "%s: no 202" % label
        else:
            assert not any(r.endswith("/IdempotencyKey") for r in refs), "%s: read has Idempotency-Key" % label
        for status, resp in (("401", "UNAUTHORIZED"), ("500", "INTERNAL"), ("503", "BUSY"), ("504", "DEADLINE")):
            assert responses.get(status, {}).get("$ref") == RESP_REF + resp, "%s: %s is not %s" % (label, status, resp)
        if "{id}" in path:
            assert responses.get("404", {}).get("$ref") == RESP_REF + "NOT_FOUND", "%s: no 404 NOT_FOUND" % label


def errors_toml():
    with open(os.path.join(ROOT, "contracts", "errors.toml"), "rb") as f:
        return {e["num"]: e for e in tomllib.load(f)["error"]}


def check_code(num, code_name):
    err = errors_toml()[num]
    status, ops = CODE_OPS[num]
    assert err["code"] == code_name, "errors.toml %d is %s" % (num, err["code"])
    assert str(err["http"]) == status, "errors.toml %d http is %s, not %s" % (num, err["http"], status)
    for name, path, method in ops:
        base = os.path.join(PATHS_DIR, name + ".yaml")
        responses = op(name, path, method).get("responses", {})
        assert status in responses, "%s %s: no %s" % (method.upper(), path, status)
        resp, _ = deref(responses[status], base)
        codes = resp.get("x-error-codes", [])
        assert num in codes, "%s %s: %s x-error-codes %s lacks %d" % (method.upper(), path, status, codes, num)
        schema = resp.get("content", {}).get("application/problem+json", {}).get("schema", {})
        assert schema.get("$ref", "").endswith("#/components/schemas/Problem"), \
            "%s %s: %s is not a Problem body" % (method.upper(), path, status)


@check("openapi_stock_alloc_docs_do_delivery_recon_parse")
def _():
    op_ids = set()
    for name in ("trades", "parties"):
        for _, _, o in operations(name):
            op_ids.add(o["operationId"])
    for name, keys in FILES.items():
        d = doc(name)
        assert isinstance(d, dict), "%s.yaml: not a mapping" % name
        assert sorted(d) == sorted(keys), "%s.yaml: top-level keys %s" % (name, list(d))
        base = os.path.join(PATHS_DIR, name + ".yaml")
        for path, node in walk(d):
            if "$ref" in node:
                resolve(node["$ref"], base)
            assert node.get("type") != "number", "%s.yaml%s: type number" % (name, path)
        for path, method, o in operations(name):
            oid = o.get("operationId")
            assert oid and o.get("summary"), "%s %s: operationId/summary missing" % (method.upper(), path)
            assert oid not in op_ids, "duplicate operationId %s" % oid
            op_ids.add(oid)
            if "{id}" in path:
                assert {"$ref": PARAM_REF + "Id"} in d[path].get("parameters", []), "%s: no path-level Id" % path
            if method != "patch" or path != "/bars/{id}":
                assert PARAM_REF + "IfMatch" not in param_refs(o), "%s %s: IfMatch" % (method.upper(), path)
    core = load_file(CORE)
    seen = 0
    for key, item in core["paths"].items():
        ref = item.get("$ref", "")
        if ref.split("#")[0] in ["paths/%s.yaml" % n for n in FILES]:
            resolve(ref, CORE)
            seen += 1
    assert seen == sum(len(v) for v in FILES.values()), "core-v1.yaml refs into the six files: %d" % seen


@check("receipts_and_bars_same_distinct_paths_exist")
def _():
    check_ops([k for k in SUCCESS if k[0] == "stock"])


@check("allotments_run_manual_and_impact_paths_exist")
def _():
    check_ops([k for k in SUCCESS if k[0] == "alloc"])
    manual = op("alloc", "/allotments/manual", "post")
    content = manual["requestBody"]["content"]
    xlsx = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
    assert list(content) == [xlsx], "manual body content types %s" % list(content)
    assert content[xlsx]["schema"] == {"type": "string", "format": "binary"}, "manual body schema"
    for path in ("/allotments/run", "/allotments/manual"):
        r202 = op("alloc", path, "post")["responses"]["202"]
        refs = [s.get("$ref") for s in r202["content"]["application/json"]["schema"]["oneOf"]]
        assert "../core-v1.yaml#/components/schemas/InProgress" in refs, "%s 202 oneOf lacks InProgress" % path
    impact = doc("alloc")["/allotments/impact"]
    assert [m for m in impact if m in METHODS] == ["get"], "impact methods"
    names = {p.get("name"): p for p in impact["get"].get("parameters", []) if "name" in p}
    assert set(names) == {"trade_id", "patch"}, "impact params %s" % list(names)
    assert all(p["in"] == "query" and p["required"] for p in names.values()), "impact params not required query"


@check("dos_approve_and_docs_file_etag_sha256")
def _():
    check_ops([k for k in SUCCESS if k[0] in ("do", "docs")])
    r200 = op("docs", "/docs/{id}/v/{n}/file", "get")["responses"]["200"]
    assert r200["content"]["application/octet-stream"]["schema"] == {"type": "string", "format": "binary"}, \
        "docs 200 is not octet-stream binary"
    etag = r200["headers"]["ETag"]
    assert "$ref" not in etag and "sha256" in etag.get("description", ""), "docs ETag does not say sha256"
    params = doc("docs")["/docs/{id}/v/{n}/file"]["parameters"]
    n = [p for p in params if p.get("name") == "n"]
    assert n and n[0]["in"] == "path" and n[0]["schema"].get("minimum") == 1, "docs n parameter"


@check("deliveries_and_recon_eod_paths_exist")
def _():
    check_ops([k for k in SUCCESS if k[0] in ("delivery", "recon")])


@check("AT-NFR-24-a_bar_allocated_is_409_code_2003")
def _():
    check_code(2003, "BAR_ALLOCATED")


@check("AT-FR-15-a_weight_tolerance_is_422_code_2004")
def _():
    check_code(2004, "WEIGHT_TOLERANCE")


@check("AT-FR-25-a_blocked_do_is_422_code_2006")
def _():
    check_code(2006, "BLOCKED_DO")


@check("series_conflict_is_409_code_2007")
def _():
    check_code(2007, "SERIES_CONFLICT")


@check("file_over_10mb_is_413_code_1004")
def _():
    check_code(1004, "PAYLOAD_TOO_LARGE")


@check("core_v1_and_errors_unchanged")
def _():
    r = subprocess.run(["git", "diff", "--quiet", "origin/main", "--", "contracts/openapi/core-v1.yaml",
                        "contracts/errors.toml", "contracts/openapi/paths/trades.yaml",
                        "contracts/openapi/paths/parties.yaml"], cwd=ROOT)
    assert r.returncode == 0, "git diff exit %d" % r.returncode


def main():
    failed = 0
    for name, err in RESULTS:
        if err is None:
            print("PASS %s" % name)
        else:
            failed += 1
            print("FAIL %s: %s" % (name, err))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
