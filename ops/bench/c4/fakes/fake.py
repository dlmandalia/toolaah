"""Fakes for the C4 bench self-test (std only, run with python3 -I).

The shell fakes next to this file exec it with their own name. test.sh and the
default run.sh mode copy the fakes into <case dir>/bin; state lives next to
that dir, so the fakes read no env and open no socket:
  <case dir>/scenario.json  messages keyed by id suffix (B1..B4, S1..), see fixtures/
  <case dir>/calls.log      one line per call: <fake name> <argv...>
  <case dir>/state/         msg ids seen by the fake stub, RSS call counter
"""

import datetime
import hashlib
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STATE = os.path.join(ROOT, "state")
MIB = 1048576


def log(name, args):
    with open(os.path.join(ROOT, "calls.log"), "a", encoding="utf-8") as f:
        f.write(" ".join([name] + [a.replace("\n", " ") for a in args]) + "\n")


def scenario():
    with open(os.path.join(ROOT, "scenario.json"), encoding="utf-8") as f:
        return json.load(f)


def iso(ms):
    t = datetime.datetime(1970, 1, 1, tzinfo=datetime.timezone.utc) + datetime.timedelta(milliseconds=ms)
    return t.strftime("%Y-%m-%dT%H:%M:%S.") + "%03dZ" % (ms % 1000)


def base_ms(s):
    t = datetime.datetime.fromisoformat(s["t0_base"].replace("Z", "+00:00"))
    return int(t.timestamp() * 1000)


def seen():
    """Suffix -> msg id for every message the fake stub delivered with a 2xx bridge status."""
    out = {}
    d = os.path.join(STATE, "ids")
    if os.path.isdir(d):
        for suffix in sorted(os.listdir(d)):
            with open(os.path.join(d, suffix), encoding="utf-8") as f:
                out[suffix] = f.read().strip()
    return out


def suffix_of(msg_id):
    return msg_id.rsplit("-", 1)[-1]


def curl(args):
    s = scenario()
    url = next(a for a in args if a.startswith("http"))
    data = None
    for i, a in enumerate(args):
        if a == "--data-binary":
            with open(args[i + 1][1:], encoding="utf-8") as f:
                data = json.load(f)
    if url.endswith("/test/reset"):
        d = os.path.join(STATE, "ids")
        if os.path.isdir(d):
            for name in os.listdir(d):
                os.remove(os.path.join(d, name))
        print(json.dumps({"status": "reset"}))
        return 0
    if url.endswith("/test/webhook"):
        msg_id = data["payload"]["message"]["id"]
        suffix = suffix_of(msg_id)
        if suffix in s.get("fail_webhook", []):
            print("curl: (7) Failed to connect to the fake stub", file=sys.stderr)
            return 7
        m = s["messages"][suffix]
        status = m.get("bridge_status", 200)
        if 200 <= status < 300:
            os.makedirs(os.path.join(STATE, "ids"), exist_ok=True)
            with open(os.path.join(STATE, "ids", suffix), "w", encoding="utf-8") as f:
                f.write(msg_id)
        print(json.dumps({"bridge_status": status, "t0": iso(base_ms(s) + m["t0_ms"])}))
        return 0
    if url.endswith("/test/sends"):
        recs = []
        for suffix, msg_id in seen().items():
            m = s["messages"][suffix]
            for send in m.get("sends", []):
                at = base_ms(s) + m["t0_ms"] + send["ms"]
                fields = {"phone": "919800000001", "message": send["text"], "reply_message_id": msg_id}
                recs.append((at, fields))
        recs.sort(key=lambda r: r[0])
        out = []
        for n, (at, fields) in enumerate(recs, 1):
            out.append({"seq": n, "kind": "text", "path": "/send/message", "fields": fields,
                        "message_id": "3EB0%020X" % n, "received_at": iso(at)})
        print(json.dumps(out))
        return 0
    print("fake curl: unknown url " + url, file=sys.stderr)
    return 22


def psql(args):
    s = scenario()
    sql = args[args.index("-c") + 1]
    ids = seen()
    rows = []
    if "from msg_claim" in sql:
        for suffix, msg_id in ids.items():
            c = s["messages"][suffix].get("claim")
            if c:
                rows.append(dict(c, key=msg_id))
    elif "from outbox" in sql:
        for suffix, msg_id in ids.items():
            for send in s["messages"][suffix].get("sends", []):
                kind = "holding" if send.get("holding") else "wa_reply"
                rows.append({"claim_key": msg_id, "kind": kind, "state": "DONE", "text": send["text"]})
    elif "from ai_attempt" in sql:
        for suffix, msg_id in ids.items():
            m = s["messages"][suffix]
            for a in m.get("attempts", []):
                r = {k: v for k, v in a.items() if k != "start_ms"}
                rows.append(dict(r, claim_key=msg_id, attempt_id=m.get("claim", {}).get("attempt_id", 1)))
    elif "from metric_rss" in sql:
        rows = [mb * MIB for mb in s.get("rss_mb", [])]
    else:
        print("fake psql: unknown query", file=sys.stderr)
        return 1
    print(json.dumps(rows))
    return 0


def attempts(args):
    s = scenario()
    keys = args[1:]
    for key in keys:
        m = s["messages"].get(suffix_of(key))
        if not m:
            continue
        for a in m.get("attempts", []):
            print(json.dumps(dict(a, claim_key=key, attempt_id=m.get("claim", {}).get("attempt_id", 1))))
    return 0


def rss(_args):
    vals = scenario().get("rss_mb", [])
    if not vals:
        return 0
    os.makedirs(STATE, exist_ok=True)
    p = os.path.join(STATE, "rss")
    n = int(open(p).read()) if os.path.exists(p) else 0
    with open(p + ".tmp", "w") as f:
        f.write(str(n + 1))
    os.replace(p + ".tmp", p)  # the sampler may be killed mid-call
    print(vals[min(n, len(vals) - 1)] * MIB)
    return 0


def docker(args):
    if args[:2] != ["image", "inspect"]:
        print("fake docker: only image inspect", file=sys.stderr)
        return 1
    print("sha256:" + hashlib.sha256(args[-1].encode()).hexdigest())
    return 0


def main():
    name, args = sys.argv[1], sys.argv[2:]
    log(name, args)
    fakes = {"curl": curl, "psql": psql, "attempts": attempts, "rss": rss, "docker": docker}
    if name in fakes:
        return fakes[name](args)
    return 0


sys.exit(main())
