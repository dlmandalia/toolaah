#!/usr/bin/env python3
"""U0.6 evidence: check contracts/schemas/*.json against the issue's test names.

Usage: python3 evidence/U0.6/check_schemas.py [repo_root]
Stdlib + jsonschema (Draft202012Validator) only. Prints one PASS/FAIL line per
check and exits non-zero on any failure.
"""
import copy
import glob
import json
import os
import re
import sys

from jsonschema import Draft202012Validator

DRAFT = "https://json-schema.org/draft/2020-12/schema"
OPEN_OBJECTS = {"before", "after", "unit_snapshot"}
DEFAULT_CHAIN = [
    {"provider": "openai:gpt-6-luna", "cap_ms": 3000},
    {"provider": "claude:haiku", "cap_ms": None},
    {"provider": "local", "cap_ms": None},
]
CHAIN_KEYS = ["ai.chain.wa_intent", "ai.chain.doc_extract", "ai.chain.allot_extract"]
SECRET_WORDS = ("password", "token", "secret", "key")

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
SCHEMA_DIR = os.path.join(ROOT, "contracts", "schemas")
RESULTS = []


def load(name):
    with open(os.path.join(SCHEMA_DIR, name + ".schema.json"), encoding="utf-8") as f:
        return json.load(f)


def is_valid(schema, instance):
    return Draft202012Validator(schema).is_valid(instance)


def walk(node, path=""):
    """Yield (path, subschema) for every dict subschema in the tree."""
    if isinstance(node, dict):
        yield path, node
        for k, v in node.items():
            yield from walk(v, path + "/" + k)
    elif isinstance(node, list):
        for i, v in enumerate(node):
            yield from walk(v, path + "/" + str(i))


def is_object_schema(s):
    t = s.get("type")
    return t == "object" or (isinstance(t, list) and "object" in t) or "properties" in s


def property_names(schema):
    for _, s in walk(schema):
        props = s.get("properties")
        if isinstance(props, dict):
            yield from props.keys()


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


def expect(schema, instance, valid, label):
    got = is_valid(schema, instance)
    assert got == valid, "%s: expected %s, got %s" % (label, "valid" if valid else "invalid", "valid" if got else "invalid")


@check("schemas_are_valid_draft_2020_12")
def _():
    files = sorted(glob.glob(os.path.join(SCHEMA_DIR, "*.json")))
    assert files, "no files in contracts/schemas"
    for f in files:
        base = os.path.basename(f)
        assert base.endswith(".schema.json"), "%s: bad file name" % base
        with open(f, encoding="utf-8") as fh:
            d = json.load(fh)
        assert d.get("$schema") == DRAFT, "%s: $schema is not draft 2020-12" % base
        want_id = "urn:toolaah:schemas:" + base[: -len(".schema.json")]
        assert d.get("$id") == want_id, "%s: $id is not %s" % (base, want_id)
        assert d.get("title") and d.get("description"), "%s: missing title/description" % base
        Draft202012Validator.check_schema(d)
        for path, s in walk(d):
            if "$ref" in s:
                assert s["$ref"].startswith("#/$defs/"), "%s%s: $ref outside own $defs" % (base, path)
            if s.get("type") == "number" or (isinstance(s.get("type"), list) and "number" in s["type"]):
                assert path.endswith("/confidence"), "%s%s: number type outside confidence" % (base, path)
            if not is_object_schema(s):
                continue
            last = path.rsplit("/", 1)[-1]
            if last in OPEN_OBJECTS:
                continue
            assert s.get("additionalProperties") is False, "%s%s: object not closed" % (base, path)


SITE_OK = {
    "role": "primary",
    "site": "pc",
    "http": {"port": 8080},
    "db": {
        "url": "postgres://app@pg:5432/toolaah",
        "password_file": "/run/secrets/pg_app_password",
        "mon_password_file": "/run/secrets/pg_mon_password",
        "pool": {"writes": 8, "reads": 6, "outbox": 2},
        "lock_timeout_ms": 1000,
        "sync_standbys": ["vps"],
        "sync_mode": "vps",
    },
    "ai_adapter": {"url": "http://ai-adapter:8090"},
    "tailnet": {"host": "pc"},
    "limits": {"concurrency": 64, "body_bytes": 524288, "file_bytes": 10485760, "chunk_bytes": 65536},
    "paths": {},
}


@check("site_schema_rejects_env_keys")
def _():
    s = load("site")
    expect(s, SITE_OK, True, "full site instance")
    for key in ("env", "environment", "env_file"):
        for where in (None, "db", "limits"):
            inst = copy.deepcopy(SITE_OK)
            (inst if where is None else inst[where])[key] = "x"
            expect(s, inst, False, "%s in %s" % (key, where or "root"))
    inst = copy.deepcopy(SITE_OK)
    del inst["db"]["sync_mode"]
    expect(s, inst, False, "missing db.sync_mode")
    inst = copy.deepcopy(SITE_OK)
    inst["db"]["password"] = "x"
    expect(s, inst, False, "db.password")
    inst = copy.deepcopy(SITE_OK)
    inst["db"]["url"] = "postgres://app:pw@pg/toolaah"
    expect(s, inst, False, "db.url with password")
    inst = copy.deepcopy(SITE_OK)
    inst["ai_adapter"]["url"] = "http://u:pw@ai-adapter:8090"
    expect(s, inst, False, "ai_adapter.url with password")
    inst = copy.deepcopy(SITE_OK)
    inst["paths"] = {"x": "/tmp"}
    expect(s, inst, False, "unknown paths child")


@check("settings_ai_chain_default_gpt_6_luna_claude_haiku_local")
def _():
    s = load("settings")
    props = s["properties"]
    assert sorted(props) == sorted(CHAIN_KEYS), "settings properties are %s" % sorted(props)
    for k in CHAIN_KEYS:
        assert props[k].get("default") == DEFAULT_CHAIN, "%s default differs" % k
        expect(s, {k: DEFAULT_CHAIN}, True, "%s default" % k)
    expect(s, {}, True, "empty settings")
    for n in range(1, 5):
        chain = [{"provider": "p%d" % i, "cap_ms": 100} for i in range(n - 1)]
        chain.append({"provider": "local", "cap_ms": None})
        expect(s, {"ai.chain.wa_intent": chain}, True, "%d-step chain" % n)
    k = "ai.chain.wa_intent"
    expect(s, {k: []}, False, "empty chain")
    expect(s, {k: [{"provider": "local", "cap_ms": 3000}]}, False, "last cap 3000")
    for bad in (0, 1.5, -1):
        chain = [{"provider": "a", "cap_ms": bad}, {"provider": "local", "cap_ms": None}]
        expect(s, {k: chain}, False, "cap %r" % bad)
    expect(s, {k: [{"provider": "local", "cap_ms": None, "x": 1}]}, False, "extra step key")
    expect(s, {k: [{"provider": "", "cap_ms": None}]}, False, "empty provider")
    five = [{"provider": "p", "cap_ms": 100}] * 4 + [{"provider": "local", "cap_ms": None}]
    expect(s, {k: five}, False, "5 steps")
    expect(s, {"ai.chain.other": [{"provider": "local", "cap_ms": None}]}, False, "unknown ai.chain.other")
    text = json.dumps(s)
    assert set(re.findall(r"gpt-[0-9a-z.-]+", text)) == {"gpt-6-luna"}, "other OpenAI model id present"
    assert not re.search(r"qwen|llama|mistral", text, re.I), "local model name present"
    assert "mock" not in json.dumps([props[k]["default"] for k in CHAIN_KEYS]), "mock in a default"


@check("AT-NFR-23-a")
def _():
    s = load("site")
    sync = s["properties"]["db"]["properties"]["sync_mode"]
    assert "default" not in sync, "db.sync_mode has a default"
    assert sync.get("enum") == ["async", "vps", "any1", "any2"], "db.sync_mode enum differs"
    assert "sync_mode" in s["properties"]["db"]["required"], "db.sync_mode not required"
    for name in property_names(s):
        low = name.lower()
        if any(w in low for w in SECRET_WORDS):
            assert low.endswith("_file"), "secret-like property %r has no _file suffix" % name
    assert s.get("additionalProperties") is False, "site root not closed"


WA_INBOUND_OK = {"msg_id": "3EB0A1", "chat_jid": "1203@g.us", "sender": "9198@s.whatsapp.net",
                 "ts": "2026-11-27T10:00:00+05:30", "text": "buy 1 peti", "edited": False}
WA_OUTBOX_OK = {"items": [{"id": 1, "chat_jid": "1203@g.us", "kind": "reply", "reply_to": "3EB0A1",
                           "text": "ok"}], "next_cursor": None}
WA_ACK_OK = {"gowa_msg_id": "g1", "sent_at": "2026-11-27T10:00:01Z", "t0": "2026-11-27T10:00:00Z",
             "t1": "2026-11-27T10:00:00.1Z", "t7": "2026-11-27T10:00:01Z"}
WA_INTENT_OK = {"kind": "trade", "side": "buy", "party_raw": "ramesh", "party_match": None,
                "commodity": "silver", "qty": "300000", "unit": "kg", "peti": 1, "premium": "150000",
                "mcx": None, "gst_incl_price": None, "price_type": None,
                "fix_lines": [{"peti": 1, "mcx": "9000000"}], "total_mode": None, "delivery_hint": None,
                "is_limit_order": None, "reply_to_msg_id": None, "confidence": 0.9, "unsure_fields": []}
DOC_OK = {"doc_type": "invoice", "invoice_no": "INV-1", "bars": [{"bar_no": "007", "weight": "300125"}],
          "confidence": 0.8, "unsure_fields": ["invoice_no"]}
ALLOT_OK = {"allocations": [{"party": "ramesh", "bar_no": "007", "weight": "300125"}], "confidence": 1,
            "unsure_fields": []}
EVENT_OK = {"at": "2026-11-27T10:00:00Z", "actor": "wa:9198", "source": "wa", "action": "trade.create",
            "object_type": "trade", "object_id": "42", "before": None, "after": {"anything": 1},
            "version": 1, "msg_id": "3EB0A1",
            "parse": {"method": "ai", "provider": "openai:gpt-6-luna", "model": "gpt-6-luna",
                      "prompt_ver": "v1", "schema_ver": "v1", "rules_ver": None, "latency_ms": 900}}


def with_(base, **changes):
    inst = copy.deepcopy(base)
    for k, v in changes.items():
        if v is KeyError:
            del inst[k]
        else:
            inst[k] = v
    return inst


@check("wa_schemas_positive_negative")
def _():
    s = load("wa_inbound")
    expect(s, WA_INBOUND_OK, True, "wa_inbound ok")
    expect(s, with_(WA_INBOUND_OK, edited=KeyError), False, "wa_inbound missing edited")
    expect(s, with_(WA_INBOUND_OK, foo=1), False, "wa_inbound extra key")
    s = load("wa_outbox")
    expect(s, WA_OUTBOX_OK, True, "wa_outbox ok")
    bad = copy.deepcopy(WA_OUTBOX_OK)
    bad["items"][0]["kind"] = "render"
    expect(s, bad, False, "wa_outbox kind render")
    s = load("wa_ack")
    expect(s, WA_ACK_OK, True, "wa_ack ok")
    expect(s, with_(WA_ACK_OK, t7=KeyError), False, "wa_ack missing t7")


@check("ai_job_schemas_positive_negative")
def _():
    for name, ok in (("wa_intent", WA_INTENT_OK), ("doc_extract", DOC_OK), ("allot_extract", ALLOT_OK)):
        s = load(name)
        assert sorted(s["required"]) == sorted(s["properties"]), "%s: required != properties" % name
        expect(s, ok, True, "%s ok" % name)
        expect(s, with_(ok, unsure_fields=KeyError), False, "%s missing unsure_fields" % name)
        expect(s, with_(ok, extra=1), False, "%s extra key" % name)
        expect(s, with_(ok, confidence=None), False, "%s null confidence" % name)
        expect(s, with_(ok, confidence=1.5), False, "%s confidence 1.5" % name)
    s = load("wa_intent")
    expect(s, with_(WA_INTENT_OK, qty=60), False, "wa_intent qty as number")
    expect(s, with_(WA_INTENT_OK, premium=1500.5), False, "wa_intent premium as float")
    expect(s, with_(WA_INTENT_OK, side="hold"), False, "wa_intent side hold")
    expect(s, with_(WA_INTENT_OK, side=None, qty=None, fix_lines=None), True, "wa_intent nulls")
    s = load("doc_extract")
    expect(s, with_(DOC_OK, bars=[{"bar_no": 7, "weight": "1"}]), False, "doc_extract numeric bar_no")


@check("event_schema_positive_negative")
def _():
    s = load("event")
    expect(s, EVENT_OK, True, "event ok")
    expect(s, with_(EVENT_OK, before={"anything": 1}), True, "event open before")
    expect(s, with_(EVENT_OK, foo=1), False, "event unknown key")
    expect(s, with_(EVENT_OK, source="api"), False, "event source api")
    expect(s, with_(EVENT_OK, version=0), False, "event version 0")
    expect(s, with_(EVENT_OK, asset_sha256="ABC"), False, "event bad sha256")
    bad = copy.deepcopy(EVENT_OK)
    bad["parse"]["extra"] = 1
    expect(s, bad, False, "event parse extra key")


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
