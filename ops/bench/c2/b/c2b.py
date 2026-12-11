"""G7 C2 cloud-path bench with a fail-closed usage gate (U3.12b; run by run.sh).

Usage: python3 -I ops/bench/c2/b/c2b.py [flags]   (see --help)

Order (04-lld/03-w3.md §3 row U3.12b, §5, A25; RULING-0720):
1. Estimate the upper-bound plan usage (calls and tokens per step, no money)
   and write <evidence>/cost.json before anything else.
2. Read cost.json back and gate on it. Any stop sends nothing, starts no
   network or DB client, prints "flag Lakshmana (A25)" and exits 1.
3. With --live only: POST the messages to the webhook (never more than
   planned, never retried, 1 h cap), read metric_latency and ai_attempt
   through psql, write hops.json and summary.json.
The bench reads no environment variable by name. Child tools get the
environment minus *_API_KEY and *_TOKEN; only psql gets PG*.
Percentiles are nearest-rank (rank = ceil(p * n / 100); 00-bench-hooks §2).
"""

import collections
import datetime
import json
import math
import os
import re
import resource
import subprocess
import sys
import time

UNIT = "U3.12b"
N_DEFAULT = 1000
N_MIN = 1000
WALL_CAP_S = 3600
RSS_CAP_MB = 512
REPLY_MAX_MS = 60000
OUTPUT_CAP = 80
CTX_ALLOWANCE = 2048
MARGIN = 1.5
SETTLE_S = 75
POLL_S = 5
SEND_MAX_TIME_S = 10
TOOL_BACKSTOP_S = 60  # only for a hung child; curl enforces --max-time itself
COMPOSE_PROJECT = "toolaah"
STEPS = ("s1", "s2")
STEP_KEYS = ("step", "provider", "model", "limit_calls_per_window", "limit_tokens_per_window",
             "window_hours", "source", "read_on")
COST_KEYS = ("unit", "generated_at", "calls", "models", "tokens", "fall_through", "usage",
             "total_usd", "limit_usd", "status", "reason")
TOKEN_KEYS = ("input_per_call", "input_method", "margin", "output_cap")
USAGE_KEYS = ("step", "est_calls", "est_tokens")
FALL_THROUGH = "every call pays s1 and s2 (upper bound)"
INPUT_METHOD = ("ceil(margin x B / 3), B = bytes of prompts/job_a/v1/{system.txt, schema.json, "
                "examples.jsonl, user.tmpl} + docs/ai-prompts.md §3 header + 2048 ctx allowance "
                "+ longest message")
PROMPT_FILES = ("system.txt", "schema.json", "examples.jsonl", "user.tmpl")
CLOCKS = tuple(f"t{i}" for i in range(8))
HIST_LE_MS = (10, 25, 50, 100, 250, 500, 1000, 2500, 5000, 8000, 15000, 30000, 60000, None)
FLAG = "flag Lakshmana (A25)"

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", "..", ".."))

USAGE = """\
Usage: bash ops/bench/c2/b/run.sh [flags]
       bash ops/bench/c2/b/run.sh --help

G7 C2 cloud path (U3.12b): n >= 1000 WA-text messages down job A (wa_intent).
Every run first writes <evidence>/cost.json: the upper-bound plan usage, every
call paying s1 and s2, input = ceil(1.5 x bytes / 3), output cap 80 tokens.
No money is computed (total_usd and limit_usd stay null).

  --n <int>              planned messages, default 1000 (--live needs >= 1000)
  --plan-limits <file>   default ops/bench/c2/b/plan-limits.json
  --evidence-dir <dir>   default evidence/g7-c2b (cost.json, summary.json, hops.json)
  --live                 operator opt-in: send the messages (uses plan usage)
  --webhook-url <url>    with --live: where GOWA-shaped messages are POSTed
  --chat-jid <jid>       with --live: the WA group the messages come from
  --wall-cap-s <int>     run cap in seconds, 1..3600, default 3600
  --fake                 self-test mode: curl, psql and docker are fakes on PATH;
                         summary mode "fake", pass always false
  --cost-json <file>     with --fake only: the gate reads <file> back instead
  --messages <file>      with --fake only: message set instead of golden.jsonl

Gate (fail closed). The messages are sent only when all hold:
  a. cost.json reads back from disk, parses and has every field;
  b. its calls equal --n and its models equal plan-limits.json;
  c. status is "proceed" (every plan limit, source and read_on present and
     well formed, estimated calls and tokens within every limit);
  d. --live was passed.
Any stop sends nothing, starts no network or DB client, prints a line with
"flag Lakshmana (A25)" and the reason (missing, over_limit, cost_json_*,
calls_mismatch, models_mismatch), writes it to summary.json "flag" and exits 1.
Without --live a "proceed" estimate is a dry run: exit 0, no call.
Live pass: n >= 1000 cloud rows, every reply <= 60 s from t0, at most one
committed attempt per claim_key, no local step, no failed send, wall <= 1 h,
runner peak RSS <= 512 MB. DB access: psql with the libpq PG* variables.
Exit codes: 0 dry run or run passed (fake: every gate held), 1 stop or a
rule failed, 2 usage error.
"""


def log(line):
    print(f"c2b: {line}", flush=True)


def die(msg):
    print(f"c2b: {msg}", file=sys.stderr)
    sys.exit(2)


def parse_args(argv):
    a = {"n": N_DEFAULT, "plan_limits": os.path.join(HERE, "plan-limits.json"),
         "evidence_dir": os.path.join(ROOT, "evidence", "g7-c2b"), "live": False, "fake": False,
         "webhook_url": None, "chat_jid": None, "wall_cap_s": WALL_CAP_S, "cost_json": None,
         "messages": None}
    valued = {"--n", "--plan-limits", "--evidence-dir", "--webhook-url", "--chat-jid",
              "--wall-cap-s", "--cost-json", "--messages"}
    i = 0
    while i < len(argv):
        arg = argv[i]
        if arg == "--help":
            print(USAGE, end="")
            sys.exit(0)
        elif arg in ("--live", "--fake"):
            a[arg[2:]] = True
            i += 1
        elif arg in valued:
            if i + 1 >= len(argv) or argv[i + 1] == "":
                die(f"{arg} needs a value")
            a[arg[2:].replace("-", "_")] = argv[i + 1]
            i += 2
        else:
            die(f"unknown argument: {arg} (see --help)")
    for key, lo, hi in (("n", 1, None), ("wall_cap_s", 1, WALL_CAP_S)):
        v = a[key]
        if isinstance(v, str):
            if not re.fullmatch(r"[0-9]+", v):
                die(f"--{key.replace('_', '-')} must be a positive integer")
            v = int(v)
        if v < lo or (hi is not None and v > hi):
            die(f"--{key.replace('_', '-')} must be {lo}..{hi}" if hi else f"--{key} must be >= {lo}")
        a[key] = v
    for key in ("cost_json", "messages"):
        if a[key] is not None and not a["fake"]:
            die(f"--{key.replace('_', '-')} is a self-test seam: it needs --fake")
    if a["live"]:
        if a["n"] < N_MIN:
            die(f"--live needs --n >= {N_MIN} (got {a['n']})")
        if not a["webhook_url"] or not re.fullmatch(r"https?://\S+", a["webhook_url"]):
            die("--live needs --webhook-url http(s)://...")
        if not a["chat_jid"] or not re.fullmatch(r"\S+", a["chat_jid"]):
            die("--live needs --chat-jid <jid>")
    return a


# ---- estimate ----------------------------------------------------------------


def is_count(v):
    return isinstance(v, int) and not isinstance(v, bool) and v >= 0


def is_date(v):
    if not isinstance(v, str) or not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", v):
        return False
    try:
        datetime.date.fromisoformat(v)
    except ValueError:
        return False
    return True


def step_ok(m):
    hours = m["window_hours"]
    return (isinstance(m["provider"], str) and m["provider"] != ""
            and isinstance(m["model"], str) and m["model"] != ""
            and is_count(m["limit_calls_per_window"]) and is_count(m["limit_tokens_per_window"])
            and isinstance(hours, (int, float)) and not isinstance(hours, bool)
            and math.isfinite(hours) and hours > 0
            and isinstance(m["source"], str) and re.fullmatch(r"https://\S+", m["source"]) is not None
            and is_date(m["read_on"]))


def load_plan(path):
    """Normalised models (absent keys as None) and whether every limit is usable."""
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError):
        return [], False
    steps = data.get("steps") if isinstance(data, dict) else None
    if not isinstance(steps, list):
        return [], False
    models = [{k: s.get(k) for k in STEP_KEYS} if isinstance(s, dict) else dict.fromkeys(STEP_KEYS)
              for s in steps]
    ok = [m["step"] for m in models] == list(STEPS) and all(step_ok(m) for m in models)
    return models, ok


def load_messages(path):
    """[(text, sender)] from a golden-style jsonl, or None when unusable."""
    out = []
    try:
        with open(path, encoding="utf-8") as f:
            for line in f:
                if not line.strip():
                    continue
                inp = json.loads(line)["input"]
                text, sender = inp["text"], inp["sender"]
                if not isinstance(text, str) or text == "" or not isinstance(sender, str):
                    return None
                out.append((text, sender))
    except (OSError, ValueError, KeyError, TypeError):
        return None
    return out or None


def header_bytes():
    """Bytes of the fenced block under "## 3." in docs/ai-prompts.md, or None."""
    try:
        with open(os.path.join(ROOT, "docs", "ai-prompts.md"), "rb") as f:
            lines = f.read().split(b"\n")
    except OSError:
        return None
    state, total = 0, 0
    for line in lines:
        if state == 0 and line.startswith(b"## 3."):
            state = 1
        elif state == 1 and line.startswith(b"```"):
            state = 2
        elif state == 2:
            if line.startswith(b"```"):
                return total
            total += len(line) + 1
    return None


def estimate(a, generated_at, models, plan_ok, messages):
    calls = a["n"]
    files = None
    try:
        files = sum(os.path.getsize(os.path.join(ROOT, "prompts", "job_a", "v1", p)) for p in PROMPT_FILES)
    except OSError:
        pass
    header = header_bytes()
    longest = max(len(t.encode("utf-8")) for t, _ in messages) if messages else None
    ipc = total = None
    if files is not None and header is not None and longest is not None:
        total = files + header + CTX_ALLOWANCE + longest
        ipc = -(-(3 * total) // 6)  # ceil(1.5 * B / 3), exact in integers
    est_tokens = calls * (ipc + OUTPUT_CAP) if ipc is not None else None
    usage = [{"step": s, "est_calls": calls, "est_tokens": est_tokens, "actual_calls": None,
              "actual_tokens": None, "tokens_unknown": None} for s in STEPS]
    if not plan_ok or ipc is None:
        status, reason = "stop", "missing"
    elif any(calls > m["limit_calls_per_window"] or est_tokens > m["limit_tokens_per_window"] for m in models):
        status, reason = "stop", "over_limit"
    else:
        status, reason = "proceed", None
    return {
        "unit": UNIT,
        "generated_at": generated_at,
        "calls": calls,
        "models": models,
        "tokens": {"input_per_call": ipc, "input_method": INPUT_METHOD, "margin": MARGIN,
                   "output_cap": OUTPUT_CAP,
                   "bytes": {"prompt_files": files, "header": header, "ctx_allowance": CTX_ALLOWANCE,
                             "longest_message": longest, "total": total}},
        "fall_through": FALL_THROUGH,
        "usage": usage,
        "total_usd": None,
        "limit_usd": None,
        "status": status,
        "reason": reason,
    }


# ---- gate --------------------------------------------------------------------


def missing_field(d):
    if not isinstance(d, dict):
        return "(object)"
    for k in COST_KEYS:
        if k not in d:
            return k
    if not isinstance(d["tokens"], dict):
        return "tokens"
    for k in TOKEN_KEYS:
        if k not in d["tokens"]:
            return f"tokens.{k}"
    if not isinstance(d["models"], list) or not all(isinstance(m, dict) and all(k in m for k in STEP_KEYS)
                                                    for m in d["models"]):
        return "models"
    if not isinstance(d["usage"], list) or not all(isinstance(u, dict) and all(k in u for k in USAGE_KEYS)
                                                   for u in d["usage"]):
        return "usage"
    return None


def gate(path, calls, models):
    """None when the paid path may start (bar --live), else the stop reason."""
    try:
        with open(path, "rb") as f:
            raw = f.read()
    except OSError:
        return "cost_json_missing"
    try:
        d = json.loads(raw)
    except ValueError:
        return "cost_json_invalid"
    field = missing_field(d)
    if field:
        return f"cost_json_incomplete ({field})"
    if not is_count(d["calls"]) or d["calls"] != calls:
        return "calls_mismatch"
    if d["models"] != models:
        return "models_mismatch"
    if d["status"] != "proceed":
        return d["reason"] if d["reason"] in ("missing", "over_limit") else "status_stop"
    usage = {u["step"]: u for u in d["usage"]}
    for m in models:
        u = usage.get(m["step"])
        if u is None:
            return "cost_json_incomplete (usage)"
        if not (is_count(u["est_calls"]) and is_count(u["est_tokens"])
                and u["est_calls"] <= m["limit_calls_per_window"]
                and u["est_tokens"] <= m["limit_tokens_per_window"]):
            return "over_limit"
    return None


# ---- live run ----------------------------------------------------------------


def child_env(pg):
    """The environment for a child tool, minus key and token variables (and PG*)."""
    env = dict(os.environ)
    for k in list(env):
        if k.endswith(("_API_KEY", "_TOKEN")) or (not pg and k.startswith("PG")):
            del env[k]
    return env


def tool(argv, pg=False, timeout=TOOL_BACKSTOP_S):
    """(exit code, stdout); stderr is never echoed. 127 when the tool is absent."""
    try:
        p = subprocess.run(argv, env=child_env(pg), stdin=subprocess.DEVNULL, capture_output=True,
                           text=True, timeout=timeout)
    except FileNotFoundError:
        return 127, ""
    except subprocess.TimeoutExpired:
        return 124, ""
    return p.returncode, p.stdout


def psql_json(sql):
    rc, out = tool(["psql", "-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1", "-c", sql], pg=True)
    if rc != 0:
        return None
    try:
        rows = json.loads(out.strip() or "[]")
    except ValueError:
        return None
    return rows if isinstance(rows, list) and all(isinstance(r, dict) for r in rows) else None


SQL_ROWS = ("select coalesce(json_agg(t), '[]') from (select " + ", ".join(CLOCKS)
            + ", outcome from metric_latency where path = 'cloud') t")


def sql_attempts(prefix):
    return ("select coalesce(json_agg(t), '[]') from (select claim_key, attempt_id, provider, model, "
            f"outcome, ms, queue_ms, tokens from ai_attempt where claim_key like '{prefix}%') t")


def row_key(r):
    return tuple(r.get(k) for k in CLOCKS + ("outcome",))


def new_rows(before, after):
    """after minus before as multisets: the rows this run added."""
    left = collections.Counter(row_key(r) for r in before)
    out = []
    for r in after:
        k = row_key(r)
        if left[k] > 0:
            left[k] -= 1
        else:
            out.append(r)
    return out


def num(v):
    return int(v) if isinstance(v, float) and v.is_integer() else v


def pct(values, p):
    if not values:
        return None
    s = sorted(values)
    return num(s[max(1, -(-p * len(s) // 100)) - 1])


def us_to_ms(a, b):
    return num((b - a) / 1000)


def hop_stats(values, cross_host):
    hist, lo = [], None
    for le in HIST_LE_MS:  # bucket (lo, le]; le null = no upper bound
        hist.append({"le_ms": le, "count": sum(1 for v in values if (lo is None or v > lo) and (le is None or v <= le))})
        lo = le
    return {"n": len(values), "p50_ms": pct(values, 50), "p95_ms": pct(values, 95),
            "p99_ms": pct(values, 99), "max_ms": num(max(values)) if values else None,
            "cross_host": cross_host, "histogram": hist}


def image_digests(failures):
    rc, out = tool(["docker", "ps", "--filter", f"label=com.docker.compose.project={COMPOSE_PROJECT}",
                    "--format", "{{.Image}}"])
    images = sorted({i.strip() for i in out.splitlines() if i.strip().startswith("toolaah-")}) if rc == 0 else []
    if not images:
        failures.append(f"image digests unreadable: no running toolaah-* image in compose project {COMPOSE_PROJECT}")
        return []
    digests = []
    for img in images:
        rc, out = tool(["docker", "image", "inspect", "--format", "{{.Id}}", img])
        if rc == 0 and out.strip().startswith("sha256:"):
            digests.append(f"{img}@{out.strip()}")
        else:
            failures.append(f"image digest unreadable: {img}")
    return digests


def tokens_of(attempt):
    """An attempt's tokens, or None when null or not a count."""
    t = attempt.get("tokens")
    return t if is_count(t) else None


def sender_jid(sender):
    return re.sub(r"[^0-9]", "", sender) + "@s.whatsapp.net"


def run_live(a, cost, models, messages, prefix, start, failures):
    """Send, read back and measure. Returns (numbers update, hops, digests)."""
    numbers = {}
    digests = image_digests(failures)
    before = psql_json(SQL_ROWS)
    if before is None:
        failures.append("db read failed: metric_latency (before the run); nothing sent")
        return numbers, None, digests
    cap = a["wall_cap_s"]
    sent = send_failed = 0
    for i in range(a["n"]):
        if time.monotonic() - start >= cap:
            failures.append(f"cap exceeded: wall {cap} s reached after {sent} of {a['n']} sends")
            break
        text, sender = messages[i % len(messages)]
        body = json.dumps({"chat_id": a["chat_jid"], "sender_id": sender_jid(sender),
                           "timestamp": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
                           "message": {"id": f"{prefix}{i + 1:06d}", "text": text}})
        rc, out = tool(["curl", "-s", "-o", "/dev/null", "-w", "%{http_code}", "--max-time", str(SEND_MAX_TIME_S),
                        "-H", "Content-Type: application/json", "-X", "POST", "--data-binary", body,
                        a["webhook_url"]], timeout=TOOL_BACKSTOP_S)
        sent += 1
        if rc != 0 or not re.fullmatch(r"2[0-9][0-9]", out.strip()):
            send_failed += 1
    numbers.update(sent=sent, send_failed=send_failed)
    log(f"sent {sent} of {a['n']} ({send_failed} failed, none retried)")
    if send_failed:
        failures.append(f"send failed: {send_failed} of {sent} (not retried)")

    target = sent - send_failed
    deadline = min(time.monotonic() + SETTLE_S, start + cap)
    while True:
        after = psql_json(SQL_ROWS)
        if after is None:
            failures.append("db read failed: metric_latency (after the run)")
            return numbers, None, digests
        rows = new_rows(before, after)
        if sum(1 for r in rows if r.get("t7") is not None) >= target or time.monotonic() + POLL_S > deadline:
            break
        time.sleep(POLL_S)
    attempts = psql_json(sql_attempts(prefix))
    if attempts is None:
        failures.append("db read failed: ai_attempt")
        attempts = []

    e2e = [us_to_ms(r["t0"], r["t7"]) for r in rows if r.get("t0") is not None and r.get("t7") is not None]
    no_reply = len(rows) - len(e2e)
    over = sum(1 for v in e2e if v > REPLY_MAX_MS)
    n = len(e2e)
    hops = {}
    for h in range(7):
        a_, b_ = CLOCKS[h], CLOCKS[h + 1]
        vals = [us_to_ms(r[a_], r[b_]) for r in rows if r.get(a_) is not None and r.get(b_) is not None]
        hops[f"{a_}_{b_}"] = hop_stats(vals, h in (1, 6))
    hops["t0_t7"] = hop_stats(e2e, True)

    ok_per_claim = collections.Counter(t.get("claim_key") for t in attempts if t.get("outcome") == "ok")
    dups = sum(1 for c in ok_per_claim.values() if c > 1)
    local = sum(1 for t in attempts if t.get("provider") == "local_qwen")
    pm = collections.Counter((t.get("provider"), t.get("model")) for t in attempts)
    providers = [{"provider": p, "model": m, "attempts": c} for (p, m), c in sorted(pm.items(), key=str)]
    for u, m in zip(cost["usage"], models):
        mine = [t for t in attempts if t.get("provider") == m["provider"] and t.get("model") == m["model"]]
        u["actual_calls"] = len(mine)
        u["actual_tokens"] = sum(tokens_of(t) or 0 for t in mine)
        u["tokens_unknown"] = sum(1 for t in mine if tokens_of(t) is None)
    checks = {"reply_le_60s": over == 0 and no_reply == 0, "one_committed_attempt": dups == 0,
              "no_local_step": local == 0}
    if over:
        failures.append(f"reply over 60 s from t0: {over} cloud rows")
    if no_reply:
        failures.append(f"no reply (t0 or t7 null): {no_reply} cloud rows")
    if dups:
        failures.append(f"more than one committed attempt: {dups} claim_keys")
    if local:
        failures.append(f"local step on the cloud path (Qwen off, ADR-025): {local} attempts")
    if n < N_MIN:
        failures.append(f"n below {N_MIN}: {n} cloud rows with t0 and t7")
    numbers.update(n=n, p50_ms=pct(e2e, 50), p95_ms=pct(e2e, 95), p99_ms=pct(e2e, 99),
                   p99_indicative=n < N_MIN, actual_tokens=sum(tokens_of(t) or 0 for t in attempts),
                   providers=providers, checks=checks)
    log(f"cloud rows n {n}: p50 {numbers['p50_ms']} ms, p95 {numbers['p95_ms']} ms, p99 {numbers['p99_ms']} ms "
        f"({'indicative' if n < N_MIN else 'non-indicative'}, nearest-rank)")
    for u in cost["usage"]:
        log(f"usage {u['step']}: est {u['est_calls']} calls / {u['est_tokens']} tokens; "
            f"actual {u['actual_calls']} calls / {u['actual_tokens']} tokens ({u['tokens_unknown']} attempts without tokens)")
    return numbers, {"unit": UNIT, "n": n, "hops": hops}, digests


# ---- output ------------------------------------------------------------------


def write_json(path, obj):
    tmp = f"{path}.tmp{os.getpid()}"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(obj, f, indent=2)
        f.write("\n")
    os.replace(tmp, path)


def peak_rss_mb():
    kb = max(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
             resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)
    return round(kb / 1024, 1)


def main(argv):
    a = parse_args(argv)
    start = time.monotonic()
    now = datetime.datetime.now(datetime.timezone.utc)
    generated_at = now.strftime("%Y-%m-%dT%H:%M:%SZ")
    prefix = f"c2b-{now.strftime('%Y%m%d%H%M%S')}-{os.getpid()}-"
    ev = a["evidence_dir"]
    try:
        os.makedirs(ev, exist_ok=True)
    except OSError:
        die(f"cannot create --evidence-dir: {ev}")
    mode = "fake" if a["fake"] else "live" if a["live"] else "dry"

    # 1. estimate, written first
    models, plan_ok = load_plan(a["plan_limits"])
    messages = load_messages(a["messages"] or os.path.join(ROOT, "prompts", "job_a", "v1", "golden.jsonl"))
    cost = estimate(a, generated_at, models, plan_ok, messages)
    cost_path = os.path.join(ev, "cost.json")
    write_json(cost_path, cost)
    log(f"cost.json {cost_path}: calls {cost['calls']}, input_per_call {cost['tokens']['input_per_call']}, "
        f"est tokens per step {cost['usage'][0]['est_tokens']}; status {cost['status']}, reason {cost['reason']}")

    # 2. gate on the file read back from disk
    reason = gate(a["cost_json"] or cost_path, a["n"], models)
    failures, digests, hops, flag = [], [], None, None
    numbers = {"n": None, "p50_ms": None, "p95_ms": None, "p99_ms": None, "p99_indicative": None,
               "wall_s": None, "runner_max_rss_mb": None, "est_cost_usd": None, "actual_cost_usd": None,
               "actual_tokens": None, "sent": None, "send_failed": None, "usage": cost["usage"],
               "providers": [], "checks": {"reply_le_60s": None, "one_committed_attempt": None,
                                           "no_local_step": None}}
    if reason is not None:
        flag = f"{FLAG}: {reason}"
        log(f"STOP {reason}: no call made; {flag}")
    elif not a["live"]:
        log("dry run: estimate proceeds, no --live, no call made")
    else:
        # 3. live run (fakes on PATH in the self-test)
        log(f"gate open: {mode} run of {a['n']} messages to {a['webhook_url']}")
        update, hops, digests = run_live(a, cost, models, messages, prefix, start, failures)
        numbers.update(update)
        write_json(cost_path, cost)
        if hops is not None:
            write_json(os.path.join(ev, "hops.json"), hops)

    wall = time.monotonic() - start
    rss = peak_rss_mb()
    numbers.update(wall_s=round(wall, 1), runner_max_rss_mb=rss)
    ran = reason is None and a["live"]
    if ran and wall > a["wall_cap_s"] and not any(f.startswith("cap exceeded: wall") for f in failures):
        failures.append(f"cap exceeded: wall {wall:.1f} s > {a['wall_cap_s']} s")
    if ran and rss > RSS_CAP_MB:
        failures.append(f"cap exceeded: runner peak RSS {rss} MB > {RSS_CAP_MB} MB")
    git = subprocess.run(["git", "-C", ROOT, "rev-parse", "HEAD"], capture_output=True, text=True)
    commit = git.stdout.strip() if git.returncode == 0 else ""
    if ran and not commit:
        failures.append("commit unknown: git rev-parse HEAD failed")
    for f in failures:
        log(f"FAIL {f}")
    numbers["failures"] = failures
    passed = mode == "live" and ran and not failures
    write_json(os.path.join(ev, "summary.json"), {
        "unit": UNIT, "commit": commit, "image_digests": digests, "pass": passed, "mode": mode,
        "flag": flag, "numbers": numbers})
    log(f"summary {os.path.join(ev, 'summary.json')}: mode {mode}, pass {str(passed).lower()}; "
        f"wall {numbers['wall_s']} s, runner peak RSS {rss} MB")
    if reason is not None:
        return 1
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
