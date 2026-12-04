#!/usr/bin/env python3
"""U2.21 evidence: check the golden WA booking corpus and the wa_intent fixtures.

Usage: python3 evidence/U2.21/check_corpus.py [repo_root]
Stdlib + jsonschema (Draft202012Validator) only. Covers spec requirements 2-6:
case files, test ids, a fixture per AI-path body, fixture shape and schema, and
the key index. Keys use the recipe of toolaah-ai-adapter/src/mock/mod.rs
fixture_key: sha256(job + "\\n" + prompt_ver + "\\n" + canonical_input).
Prints the counts and one PASS/FAIL line, and exits non-zero on any failure.
"""
import glob
import hashlib
import json
import os
import sys

from jsonschema import Draft202012Validator

JOB = "wa_intent"
PROMPT_VER = "p1"
CASE_IDS = (
    ["GC-01" + c for c in "abcdefghi"]
    + ["GC-02" + c for c in "abcde"]
    + ["GC-03a", "GC-03b", "GC-04a", "GC-04b"]
)
TEST_IDS = [
    "AT-FR-7-a",
    "AT-FR-70-a",
    "AT-FR-108-a",
    "AT-FR-13-a",
    "golden_wa_set_wired_corpus_p_smoke",
]
MSG_KEYS = {"event", "device_id", "payload"}
PAYLOAD_KEYS = {"id", "chat_id", "from", "from_name", "timestamp", "is_from_me", "body"}
FIXTURE_KEYS = {"outcome", "json", "delay_ms"}
OUTCOMES = {"ok", "timeout", "limit", "error", "invalid"}
MONEY_QTY = ("qty", "premium", "mcx", "gst_incl_price")

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
CASE_DIR = os.path.join(ROOT, "tests", "golden", "booking")
FIX_DIR = os.path.join(ROOT, "tests", "ai-fixtures", JOB)
INDEX = os.path.join(ROOT, "tests", "ai-fixtures", JOB + ".keys.jsonl")
SCHEMA = os.path.join(ROOT, "contracts", "schemas", JOB + ".schema.json")
ERRORS = []


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def fail(msg):
    ERRORS.append(msg)
    print("FAIL " + msg)


def canonical(value):
    """Compact JSON, keys sorted (code point order = UTF-8 byte order), non-ASCII kept."""
    return json.dumps(value, separators=(",", ":"), sort_keys=True, ensure_ascii=False)


def fixture_key(job, prompt_ver, input_obj):
    data = job + "\n" + prompt_ver + "\n" + canonical(input_obj)
    return hashlib.sha256(data.encode("utf-8")).hexdigest()


def messages(case):
    msgs = case["wa_msg_json"]
    return msgs if isinstance(msgs, list) else [msgs]


def check_cases():
    files = sorted(glob.glob(os.path.join(CASE_DIR, "gc-*.json")))
    cases = []
    for path in files:
        name = os.path.basename(path)
        try:
            case = load(path)
            exp = case["expect"]
            for k in ("writes", "asks"):
                v = exp[k]
                if not (isinstance(v, int) and not isinstance(v, bool) and v >= 0):
                    fail(f"{name}: expect.{k} is not a non-negative integer")
            if not (exp["reply_re"] is None or isinstance(exp["reply_re"], str)):
                fail(f"{name}: expect.reply_re is not a string or null")
            if not isinstance(exp["eyes"], bool):
                fail(f"{name}: expect.eyes is not a boolean")
            case["chat_line"]
            msgs = messages(case)
            if not msgs:
                fail(f"{name}: wa_msg_json is empty")
            for m in msgs:
                if set(m) != MSG_KEYS or not PAYLOAD_KEYS <= set(m["payload"]):
                    fail(f"{name}: wa_msg_json is not the GOWA webhook shape")
                elif not isinstance(m["payload"]["body"], str):
                    fail(f"{name}: payload.body is not a string")
            cases.append(case)
        except (KeyError, TypeError, ValueError) as e:
            fail(f"{name}: does not load as a case ({e!r})")
    ids = [c.get("id") for c in cases]
    if sorted(ids) != sorted(CASE_IDS):
        fail(f"case ids {ids} != {CASE_IDS}")
    for tid in TEST_IDS:
        if not any(tid in c.get("at_ids", []) for c in cases):
            fail(f"test id {tid} is on no case")
    for c in cases:
        for tid in c.get("at_ids", []):
            if tid not in TEST_IDS:
                fail(f"{c.get('id')}: unknown test id {tid}")
    print(f"cases: {len(cases)} ({', '.join(ids)})")
    return cases


def check_fixtures(validator):
    files = sorted(glob.glob(os.path.join(FIX_DIR, "*.json")))
    stems = set()
    schema_ok = 0
    for path in files:
        stem = os.path.basename(path)[: -len(".json")]
        stems.add(stem)
        fx = load(path)
        if not (isinstance(fx, dict) and set(fx) <= FIXTURE_KEYS and "outcome" in fx):
            fail(f"fixture {stem}: keys {sorted(fx)} not within {sorted(FIXTURE_KEYS)}")
            continue
        if fx["outcome"] not in OUTCOMES:
            fail(f"fixture {stem}: outcome {fx['outcome']!r}")
            continue
        if fx["outcome"] != "ok":
            continue
        errs = [e.message for e in validator.iter_errors(fx.get("json"))]
        for k in MONEY_QTY:
            v = (fx.get("json") or {}).get(k)
            if v is not None and not isinstance(v, str):
                errs.append(f"{k} is not an integer string")
        for line in (fx.get("json") or {}).get("fix_lines") or []:
            if line.get("mcx") is not None and not isinstance(line["mcx"], str):
                errs.append("fix_lines.mcx is not an integer string")
        if errs:
            fail(f"fixture {stem}: schema: {errs}")
        else:
            schema_ok += 1
    print(f"fixtures: {len(files)}, ok-outcome schema passes: {schema_ok}")
    return stems


def check_index(stems):
    keys = set()
    matched = 0
    with open(INDEX, encoding="utf-8") as f:
        lines = [json.loads(l) for l in f if l.strip()]
    for line in lines:
        if set(line) != {"job", "prompt_ver", "input", "key"}:
            fail(f"index line has keys {sorted(line)}")
            continue
        want = fixture_key(line["job"], line["prompt_ver"], line["input"])
        if line["job"] != JOB or line["prompt_ver"] != PROMPT_VER:
            fail(f"index line {line['key']}: job/prompt_ver {line['job']}/{line['prompt_ver']}")
        if want != line["key"]:
            fail(f"index key {line['key']} != recomputed {want}")
        else:
            matched += 1
        keys.add(line["key"])
    if len(keys) != len(lines):
        fail("index has duplicate keys")
    if keys != stems:
        fail(f"index keys != fixture names: only index {sorted(keys - stems)}, only files {sorted(stems - keys)}")
    print(f"index lines: {len(lines)}, keys matched: {matched}/{len(lines)}, index = fixture names: {keys == stems}")


def check_ai_paths(cases, stems):
    bodies = []
    for c in cases:
        if c.get("path") == "cloud":
            bodies += [m["payload"]["body"] for m in messages(c)]
    missing = [b for b in bodies if fixture_key(JOB, PROMPT_VER, {"text": b}) not in stems]
    for b in missing:
        fail(f"no fixture for cloud-path body {b!r}")
    all_bodies = {m["payload"]["body"] for c in cases for m in messages(c)}
    print(f"cloud-path messages: {len(bodies)}, missing fixtures: {len(missing)}; distinct bodies: {len(all_bodies)}")


def main():
    validator = Draft202012Validator(load(SCHEMA))
    cases = check_cases()
    stems = check_fixtures(validator)
    check_index(stems)
    check_ai_paths(cases, stems)
    if ERRORS:
        print(f"FAIL check_corpus: {len(ERRORS)} error(s)")
        return 1
    print("PASS check_corpus: cases, test ids, fixture keys, schema, index")
    return 0


if __name__ == "__main__":
    sys.exit(main())
