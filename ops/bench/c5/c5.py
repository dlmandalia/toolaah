"""Parsing, gates and summary.json for the C5 hooks (U3.15; run by run.sh).

Usage: python3 -I ops/bench/c5/c5.py <command> <args...>
run.sh runs the external tools and keeps their raw output in a temp dir; this
helper parses it, applies the gates of ops/bench/c5/README.md, writes one JSON
object per hook and merges them into summary.json. Log lines go to stdout.
Percentiles are nearest-rank (rank = ceil(p * n / 100);
04-lld/00-bench-hooks.md §2).
"""

import datetime
import json
import os
import re
import sys

HOOKS = ("cli", "qwen", "ts", "fsync", "wsl")
LABELS = {"cli": "H-CLI", "qwen": "H-QWEN", "ts": "H-TS", "fsync": "H-FSYNC", "wsl": "H-WSL"}
HOSTS = ("linux", "windows")
N_MIN = 100
P99_MIN_N = 1000
QWEN_P95_MAX_S = 10
RTT_P99_MAX_MS = 40
WAL_P99_MAX_MS = 10
TS_PORT = "41641"
QWEN_FALLBACK = "GPU (>= 8 GB VRAM) or Qwen 1.7B for wa_intent (Dipen decides)"


def log(line):
    print(line, flush=True)


def pct(values, p):
    """Nearest-rank percentile, or None for no samples."""
    if not values:
        return None
    s = sorted(values)
    rank = max(1, -(-p * len(s) // 100))
    return num(s[rank - 1])


def num(v):
    """An int when whole, else a float rounded to 3 places."""
    v = round(float(v), 3)
    return int(v) if v.is_integer() else v


def template(hook, host=None):
    base = {"result": "NOT-RUN", "reason": "", "source": "live", "defect": None}
    if hook == "cli":
        base.update({"allow_paid": False, "n_min": N_MIN, "providers": {}})
    elif hook == "qwen":
        base.update(
            {
                "n": None,
                "errors": None,
                "p50_s": None,
                "p95_s": None,
                "p95_max_s": QWEN_P95_MAX_S,
                "threads": None,
                "physical_cores": None,
                "threads_ok": None,
                "mlock_ok": None,
                "warmup_ok": None,
                "fallback": None,
            }
        )
    elif hook == "ts":
        base.update(
            {
                "host": host,
                "rtt_p99_max_ms": RTT_P99_MAX_MS,
                "wal_fsync_p99_max_ms": WAL_P99_MAX_MS,
                "phases": {},
            }
        )
    elif hook == "fsync":
        base.update(
            {
                "rounds": 0,
                "rounds_min": 10,
                "acked_total": 0,
                "missing_total": 0,
                "torn_tail_total": 0,
                "armed": None,
            }
        )
    elif hook == "wsl":
        base.update(
            {
                "wsl": None,
                "memory_gb": None,
                "memory_min_gb": 20,
                "memory_ok": None,
                "sleep_ac_index": None,
                "sleep_ok": None,
            }
        )
    return base


def write(path, obj):
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(obj, f, indent=2)
        f.write("\n")
    os.replace(tmp, path)


def finish(path, obj, reasons, ok_reason):
    obj["result"] = "FAIL" if reasons else "PASS"
    obj["reason"] = "; ".join(reasons) if reasons else ok_reason
    write(path, obj)


def read(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return ""


# ---- not run ----------------------------------------------------------------


def cmd_notrun(out, hook, reason, source, *extra):
    """notrun <out.json> <hook> <reason> <source> [key=<json>]..."""
    host = None
    fields = {}
    for kv in extra:
        k, v = kv.split("=", 1)
        fields[k] = json.loads(v)
    obj = template(hook, fields.pop("host", host))
    obj.update(fields)
    obj.update({"result": "NOT-RUN", "reason": reason, "source": source})
    write(out, obj)


# ---- H-CLI ------------------------------------------------------------------


def cmd_cli_bodies(request_file, provider, n, out_dir, run_id, tag):
    """cli-bodies <request.json> <provider> <n> <dir> <run id> <tag>: body-<i>.json."""
    with open(request_file, encoding="utf-8") as f:
        base = json.load(f)
    for key in ("chain", "claim_key", "attempt_id"):
        base.pop(key, None)
    for i in range(1, int(n) + 1):
        body = dict(base)
        body["chain"] = [{"provider": provider, "cap_ms": None}]
        body["claim_key"] = f"c5-{run_id}-{tag}-{i}"
        body["attempt_id"] = i
        with open(os.path.join(out_dir, f"body-{i}.json"), "w", encoding="utf-8") as f:
            json.dump(body, f)


def cmd_cli(out, source, *pairs):
    """cli <out.json> <source> [<provider> <calls.tsv>]...

    calls.tsv: "<i> <http code> <curl exit> <response file>" per call.
    """
    obj = template("cli")
    obj.update({"allow_paid": True, "source": source})
    reasons = []
    for provider, calls_file in zip(pairs[0::2], pairs[1::2]):
        lat, outcomes, ok, calls, unreachable = [], {}, 0, 0, 0
        for line in read(calls_file).splitlines():
            parts = line.split()
            if len(parts) != 4:
                continue
            calls += 1
            _, code, rc, resp = parts
            outcome = None
            if rc in ("6", "7"):
                outcome = "unreachable"
                unreachable += 1
            elif rc != "0":
                outcome = f"curl_exit_{rc}"
            elif code != "200":
                outcome = f"http_{code}"
            else:
                try:
                    body = json.loads(read(resp))
                    ms = body["latency_ms"]
                    if isinstance(ms, bool) or not isinstance(ms, (int, float)):
                        raise ValueError("latency_ms")
                    lat.append(ms)
                    if body.get("status") == "ok":
                        ok += 1
                    att = body.get("attempts") or []
                    outcome = att[0].get("outcome") if att and isinstance(att[0], dict) else None
                    outcome = outcome or body.get("status") or "unknown"
                except (ValueError, KeyError, TypeError, AttributeError):
                    outcome = "bad_body"
            outcomes[outcome] = outcomes.get(outcome, 0) + 1
        p = {
            "n": len(lat),
            "calls": calls,
            "ok": ok,
            "outcomes": outcomes,
            "p50_ms": pct(lat, 50),
            "p95_ms": pct(lat, 95),
        }
        obj["providers"][provider] = p
        log(
            f"H-CLI {provider}: n {p['n']} of {calls} calls, ok {ok}, outcomes {json.dumps(outcomes, sort_keys=True)}, "
            f"p50 {p['p50_ms']} ms, p95 {p['p95_ms']} ms (nearest-rank, latency_ms)"
        )
        if calls and unreachable == calls:
            reasons.append(f"{provider}: adapter unreachable")
        elif p["n"] < N_MIN:
            reasons.append(f"{provider}: n = {p['n']} < {N_MIN}")
        elif p["p95_ms"] is None:
            reasons.append(f"{provider}: no p95")
    if not obj["providers"]:
        reasons.append("no provider in cli_providers")
    p95s = ", ".join(f"{k} {v['p95_ms']} ms" for k, v in obj["providers"].items())
    finish(out, obj, reasons, f"n >= {N_MIN} per provider; p95 {p95s}")


# ---- H-QWEN -----------------------------------------------------------------


def container_args(inspect_text):
    """The llama-server argv from `docker inspect`, or None."""
    try:
        doc = json.loads(inspect_text)
        c = doc[0] if isinstance(doc, list) else doc
    except (ValueError, IndexError, KeyError, TypeError):
        return None
    if not isinstance(c, dict):
        return None
    args = list(c.get("Args") or [])
    if not args:
        args = list((c.get("Config") or {}).get("Cmd") or [])
    return [str(a) for a in args]


def threads_of(args):
    for i, a in enumerate(args):
        if a.startswith("--threads="):
            return a.split("=", 1)[1]
        if a in ("--threads", "-t") and i + 1 < len(args):
            return args[i + 1]
    return None


def cmd_qwen(out, source, samples_file, calls, inspect_file, container, cores):
    """qwen <out.json> <source> <samples> <calls> <inspect.json> <container> <physical cores>

    samples: "<http code> <time_total s>" per completion.
    """
    obj = template("qwen")
    obj["source"] = source
    times = []
    for line in read(samples_file).splitlines():
        parts = line.split()
        if len(parts) == 2 and re.fullmatch(r"2\d\d", parts[0]):
            try:
                times.append(float(parts[1]))
            except ValueError:
                pass
    obj["n"] = len(times)
    obj["errors"] = int(calls) - len(times)
    obj["p50_s"] = pct(times, 50)
    obj["p95_s"] = pct(times, 95)
    obj["physical_cores"] = int(cores)
    want = int(cores) - 2
    reasons = []
    args = container_args(read(inspect_file))
    if args is None:
        obj["threads_ok"] = obj["mlock_ok"] = obj["warmup_ok"] = False
        reasons.append(f"docker inspect {container} failed")
    else:
        t = threads_of(args)
        obj["threads"] = int(t) if t is not None and t.isdigit() else None
        obj["threads_ok"] = obj["threads"] == want
        obj["mlock_ok"] = "--mlock" in args
        obj["warmup_ok"] = "--no-warmup" not in args
        if not obj["threads_ok"]:
            reasons.append(f"--threads {t} != physical cores {cores} - 2 = {want}")
        if not obj["mlock_ok"]:
            reasons.append("--mlock missing")
        if not obj["warmup_ok"]:
            reasons.append("warm-up off (--no-warmup)")
    log(
        f"H-QWEN config ({container}): --threads {obj['threads']} (want {want}) {obj['threads_ok']}, "
        f"--mlock {obj['mlock_ok']}, warm-up {obj['warmup_ok']}"
    )
    log(f"H-QWEN: n {obj['n']} of {calls}, errors {obj['errors']}, p50 {obj['p50_s']} s, p95 {obj['p95_s']} s (nearest-rank, time_total)")
    if obj["n"] < N_MIN:
        reasons.append(f"n = {obj['n']} < {N_MIN}")
    if obj["p95_s"] is not None and obj["p95_s"] > QWEN_P95_MAX_S:
        reasons.append(f"p95 {obj['p95_s']} s > {QWEN_P95_MAX_S} s")
        obj["fallback"] = QWEN_FALLBACK
        log(f"H-QWEN fallback (04-lld/00-bench-hooks.md §3): {QWEN_FALLBACK}; the runner changed no model setting")
    finish(out, obj, reasons, f"n {obj['n']}, p95 {obj['p95_s']} s <= {QWEN_P95_MAX_S} s, config checks hold")


# ---- H-TS -------------------------------------------------------------------

PONG = re.compile(r"pong from \S+ \(([^)]*)\) via (\S+) in ([0-9.]+)\s*ms")


def cmd_ts(out, host, source, peers_csv, phases_dir):
    """ts <out.json> <host> <source> <peers csv> <dir with load/ and upload/>

    Each phase dir: ping-<peer>.out, netcheck.out, wal.txt (ms or "missing" per sample).
    """
    obj = template("ts", host)
    obj["source"] = source
    reasons = []
    peers = [p for p in peers_csv.split(",") if p]
    for phase in ("load", "upload"):
        d = os.path.join(phases_dir, phase)
        ph = {"udp": None, "peers": {}, "wal_fsync": {}}
        udp_ok = True
        for peer in peers:
            rtts, derp, ports = [], [], []
            for m in PONG.finditer(read(os.path.join(d, f"ping-{peer}.out"))):
                via = m.group(2)
                rtts.append(float(m.group(3)))
                if via.startswith("DERP("):
                    if via not in derp:
                        derp.append(via)
                        log(f"ALERT DERP: {peer} via {via}")
                else:
                    ports.append(via.rsplit(":", 1)[-1])
            e = {
                "n": len(rtts),
                "p50_ms": pct(rtts, 50),
                "p95_ms": pct(rtts, 95),
                "p99_ms": pct(rtts, 99),
                "indicative": len(rtts) < P99_MIN_N,
                "derp": derp,
                "direct_port_41641": bool(ports) and all(p == TS_PORT for p in ports),
            }
            ph["peers"][peer] = e
            log(
                f"H-TS {host} {phase} {peer}: n {e['n']}, RTT p50 {e['p50_ms']} p95 {e['p95_ms']} p99 {e['p99_ms']} ms"
                f"{' (indicative: n < 1000)' if e['indicative'] else ''}, DERP {derp or 'none'}"
            )
            if not rtts:
                reasons.append(f"{phase}/{peer}: no pong")
                continue
            if derp:
                reasons.append(f"{phase}/{peer}: DERP pong via {', '.join(derp)}")
            if e["p99_ms"] > RTT_P99_MAX_MS:
                reasons.append(f"{phase}/{peer}: RTT p99 {e['p99_ms']} ms > {RTT_P99_MAX_MS} ms")
            if not e["direct_port_41641"]:
                udp_ok = False
        m = re.search(r"UDP:\s*(true|false)", read(os.path.join(d, "netcheck.out")))
        ph["udp"] = m.group(1) == "true" if m else None
        if ph["udp"] is not True or not udp_ok:
            reasons.append(f"{phase}: UDP 41641 not open")
        samples = read(os.path.join(d, "wal.txt")).split()
        vals = [float(v) for v in samples if re.fullmatch(r"-?[0-9]+(\.[0-9]+)?", v)]
        w = {
            "n": len(vals),
            "p99_ms": pct(vals, 99),
            "indicative": len(vals) < P99_MIN_N,
            "standby_row": bool(samples) and len(vals) == len(samples),
        }
        ph["wal_fsync"] = w
        log(
            f"H-TS {host} {phase}: netcheck UDP {ph['udp']}; VPS WAL fsync (flush_lag - write_lag) p99 {w['p99_ms']} ms "
            f"over {w['n']} samples{' (indicative)' if w['indicative'] else ''}, standby row {w['standby_row']}"
        )
        if not w["standby_row"]:
            reasons.append(f"{phase}: standby row missing in pg_stat_replication")
        elif w["p99_ms"] > WAL_P99_MAX_MS:
            reasons.append(f"{phase}: WAL fsync p99 {w['p99_ms']} ms > {WAL_P99_MAX_MS} ms")
        obj["phases"][phase] = ph
    finish(out, obj, reasons, f"direct, RTT p99 <= {RTT_P99_MAX_MS} ms, WAL fsync p99 <= {WAL_P99_MAX_MS} ms, UDP 41641 open")


def ts_combine(hosts):
    block = {"result": "NOT-RUN", "reason": "", "source": "live", "defect": None, "hosts": hosts}
    if any(h["source"] == "fakes" for h in hosts.values()):
        block["source"] = "fakes"
    fails = [f"{k}: {h['reason']}" for k, h in hosts.items() if h["result"] == "FAIL"]
    if fails:
        block["result"], block["reason"] = "FAIL", "; ".join(fails)
    elif all(h["result"] == "PASS" for h in hosts.values()):
        block["result"], block["reason"] = "PASS", "linux and windows PASS"
    else:
        state = "; ".join(f"{k} {h['result']}" + (f": {h['reason']}" if h["result"] != "PASS" else "") for k, h in hosts.items())
        block["reason"] = f"needs PASS on linux and windows ({state})"
    return block


# ---- H-FSYNC ----------------------------------------------------------------


def rounds_of(state_dir):
    out = []
    for line in read(os.path.join(state_dir, "rounds.jsonl")).splitlines():
        if line.strip():
            out.append(json.loads(line))
    return out


def cmd_fsync_verify(state_dir, k, acked_file, present_file, source):
    """fsync-verify <state dir> <round> <acked file> <present ids file> <source>"""
    k = int(k)
    if any(r.get("round") == k for r in rounds_of(state_dir)):
        print(f"c5: fsync-verify: refused: round {k} is already verified", file=sys.stderr)
        return 1
    data = read(acked_file)
    lines = data.split("\n")
    torn = 0
    if lines and lines[-1] != "":
        torn = 1
    lines = lines[:-1]
    acked = set()
    for line in lines:
        if re.fullmatch(r"[0-9]+", line):
            acked.add(int(line))
        elif line:
            torn += 1
    present = {int(v) for v in read(present_file).split() if v.isdigit()}
    missing = sorted(acked - present)
    rec = {
        "round": k,
        "acked": len(acked),
        "missing": len(missing),
        "torn_tail": torn,
        "verified_at": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "source": source,
    }
    path = os.path.join(state_dir, "rounds.jsonl")
    with open(path, "a", encoding="utf-8") as f:
        f.write(json.dumps(rec) + "\n")
        f.flush()
        os.fsync(f.fileno())
    log(f"H-FSYNC round {k}: acked {rec['acked']}, missing {rec['missing']}, torn_tail {torn}")
    if missing:
        log(f"H-FSYNC round {k}: missing ids {missing[:20]}{' ...' if len(missing) > 20 else ''}")
    return 0


def cmd_fsync(out, state_dir, rounds_min, source):
    """fsync <out.json> <state dir> <rounds min> <source when no round exists>"""
    rounds_min = int(rounds_min)
    obj = template("fsync")
    rs = rounds_of(state_dir)
    obj["rounds"] = len(rs)
    obj["rounds_min"] = rounds_min
    obj["acked_total"] = sum(int(r.get("acked", 0)) for r in rs)
    obj["missing_total"] = sum(int(r.get("missing", 0)) for r in rs)
    obj["torn_tail_total"] = sum(int(r.get("torn_tail", 0)) for r in rs)
    obj["source"] = "fakes" if any(r.get("source") == "fakes" for r in rs) else ("live" if rs else source)
    armed = [f for f in os.listdir(state_dir) if re.fullmatch(r"round-\d+\.armed", f)] if os.path.isdir(state_dir) else []
    obj["armed"] = int(armed[0][6:-6]) if armed else None
    log(
        f"H-FSYNC: {len(rs)} verified round(s) in {state_dir}, acked {obj['acked_total']}, "
        f"missing {obj['missing_total']}, torn_tail {obj['torn_tail_total']}"
        f"{', round ' + str(obj['armed']) + ' armed, not verified' if armed else ''}"
    )
    bad = [f"round {r.get('round')}: {r.get('missing')} acked txns missing" for r in rs if int(r.get("missing", 0)) > 0]
    if bad:
        obj["result"], obj["reason"] = "FAIL", "; ".join(bad)
    elif len(rs) >= rounds_min:
        obj["result"], obj["reason"] = "PASS", f"{len(rs)} power-pull rounds, 0 acked txns missing"
    else:
        obj["result"], obj["reason"] = "NOT-RUN", f"power-pull rounds {len(rs)}/{rounds_min}"
    write(out, obj)


# ---- H-WSL ------------------------------------------------------------------

UNITS = {"MB": 1 / 1024, "GB": 1, "TB": 1024}


def wsl_memory(text):
    section = None
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].strip()
        m = re.fullmatch(r"\[([^\]]+)\]", line)
        if m:
            section = m.group(1).strip().lower()
            continue
        if section == "wsl2" and "=" in line:
            k, v = (s.strip() for s in line.split("=", 1))
            if k.lower() == "memory":
                mv = re.fullmatch(r"([0-9]+(?:\.[0-9]+)?)\s*([MGT]B)", v, re.IGNORECASE)
                return num(float(mv.group(1)) * UNITS[mv.group(2).upper()]) if mv else None
    return None


def cmd_wsl(out, source, min_gb, wslconfig, powercfg_out, powercfg_rc):
    """wsl <out.json> <source> <min GB> <.wslconfig path> <powercfg output> <powercfg exit>"""
    obj = template("wsl")
    obj.update({"source": source, "wsl": True, "memory_min_gb": num(min_gb)})
    reasons = []
    if os.path.isfile(wslconfig):
        obj["memory_gb"] = wsl_memory(read(wslconfig))
        if obj["memory_gb"] is None:
            reasons.append(f"[wsl2] memory not set in {wslconfig}")
    else:
        reasons.append(f".wslconfig not found: {wslconfig}")
    obj["memory_ok"] = obj["memory_gb"] is not None and obj["memory_gb"] >= float(min_gb)
    if obj["memory_gb"] is not None and not obj["memory_ok"]:
        reasons.append(f"memory {obj['memory_gb']} GB < {obj['memory_min_gb']} GB")
    m = re.search(r"Current AC Power Setting Index:\s*(0x[0-9a-fA-F]+)", read(powercfg_out))
    if powercfg_rc == "0" and m:
        obj["sleep_ac_index"] = m.group(1)
        obj["sleep_ok"] = int(m.group(1), 16) == 0
        if not obj["sleep_ok"]:
            reasons.append(f"sleep not off (AC STANDBYIDLE {m.group(1)})")
    else:
        obj["sleep_ok"] = False
        reasons.append(f"sleep not off (powercfg query failed, exit {powercfg_rc})")
    log(f"H-WSL: {wslconfig} [wsl2] memory {obj['memory_gb']} GB (min {obj['memory_min_gb']}); sleep AC index {obj['sleep_ac_index']}")
    finish(out, obj, reasons, f"memory {obj['memory_gb']} GB >= {obj['memory_min_gb']} GB, sleep off")


# ---- summary ----------------------------------------------------------------


def open_defects(defects_dir):
    """{id: text} of defects/D-57x.md files whose status is open."""
    out = {}
    if not os.path.isdir(defects_dir):
        return out
    for name in sorted(os.listdir(defects_dir)):
        m = re.fullmatch(r"(D-57[0-9])\.md", name)
        if not m:
            continue
        text = read(os.path.join(defects_dir, name))
        st = re.search(r"^status:\s*(\S+)", text, re.MULTILINE)
        if st and st.group(1).lower() == "open":
            out[m.group(1)] = text
    return out


def link_defect(block, label, defects):
    block["defect"] = None
    if block["result"] == "FAIL":
        for did, text in defects.items():
            if label in text:
                block["defect"] = did
                break


def counts(block):
    if block["source"] != "live":
        return False
    return block["result"] == "PASS" or (block["result"] == "FAIL" and block["defect"] is not None)


def cmd_summary(path, hooks_dir, selected_csv, commit, digests_file, defects_dir, host):
    """summary <summary.json> <hooks dir> <selected csv> <commit> <digests file> <defects dir> <host>"""
    selected = set(selected_csv.split(","))
    prev = {}
    try:
        with open(path, encoding="utf-8") as f:
            doc = json.load(f)
        if isinstance(doc, dict) and isinstance(doc.get("numbers"), dict):
            prev = doc["numbers"]
    except (OSError, ValueError):
        pass
    numbers = {}
    for hook in HOOKS:
        new = os.path.join(hooks_dir, f"{hook}.json")
        if hook == "ts":
            hosts = {}
            old = prev.get("ts") if isinstance(prev.get("ts"), dict) else {}
            old_hosts = old.get("hosts") if isinstance(old.get("hosts"), dict) else {}
            for h in HOSTS:
                if h in old_hosts and isinstance(old_hosts[h], dict):
                    hosts[h] = old_hosts[h]
                else:
                    hosts[h] = template("ts", h)
                    hosts[h]["reason"] = "not run on this host yet" if "ts" in selected else "not selected"
            if "ts" in selected and os.path.isfile(new):
                with open(new, encoding="utf-8") as f:
                    hosts[host] = json.load(f)
            numbers["ts"] = ts_combine(hosts)
            if "ts" not in selected and not old_hosts:
                numbers["ts"]["reason"] = "not selected"
        elif hook in selected and os.path.isfile(new):
            with open(new, encoding="utf-8") as f:
                numbers[hook] = json.load(f)
        elif isinstance(prev.get(hook), dict):
            numbers[hook] = prev[hook]
        else:
            numbers[hook] = template(hook)
            numbers[hook]["reason"] = "not selected"
    defects = open_defects(defects_dir)
    ok = bool(re.fullmatch(r"[0-9a-f]{40}", commit))
    for hook in HOOKS:
        b = numbers[hook]
        link_defect(b, LABELS[hook], defects)
        ok = counts(b) and ok
        if hook == "ts":
            for h in b["hosts"].values():
                link_defect(h, LABELS[hook], defects)
                ok = counts(h) and ok
    digests = [line.strip() for line in read(digests_file).splitlines() if line.strip()]
    write(
        path,
        {
            "unit": "U3.15",
            "commit": commit,
            "image_digests": digests,
            "pass": ok,
            "defects": sorted(defects),
            "numbers": numbers,
        },
    )
    log("")
    for hook in HOOKS:
        b = numbers[hook]
        log(f"{LABELS[hook]} {b['result']} {b['reason']}")
    log(f"c5: pass: {'true' if ok else 'false'}")


COMMANDS = {
    "notrun": cmd_notrun,
    "cli-bodies": cmd_cli_bodies,
    "cli": cmd_cli,
    "qwen": cmd_qwen,
    "ts": cmd_ts,
    "fsync-verify": cmd_fsync_verify,
    "fsync": cmd_fsync,
    "wsl": cmd_wsl,
    "summary": cmd_summary,
}

if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[1] not in COMMANDS:
        print(f"usage: c5.py {{{','.join(COMMANDS)}}} <args...>", file=sys.stderr)
        sys.exit(2)
    sys.exit(COMMANDS[sys.argv[1]](*sys.argv[2:]) or 0)
