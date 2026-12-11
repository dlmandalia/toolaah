"""U3.14 C4 AI burst bench helper (std only), run by run.sh with python3 -I.

  c4.py payload <msg_id> <chat_jid> <sender> <text>  stub /test/webhook body on stdout
  c4.py t0min <work>                                 earliest burst t0 (ISO) on stdout
  c4.py analyse <work> <summary.json>                report on stdout, writes summary.json;
                                                     exit 0 when every gate holds, else 1

Gates: 04-lld/03-w3.md §3 row U3.14, §4 and §5; 00-contracts-api.md lines 21-25;
00-claim-state.md line 12. Work-dir files are written by run.sh (see its comments).
"""

import datetime
import json
import os
import re
import sys

CLOUD_WINDOW_MS = 5450  # cloud step budget (00-contracts-api line 23)
LOCAL_BOUND_MS = 12000  # local step budget (03-w3 §5 U3.12c)
REPLY_MAX_MS = 60000  # max reply (00-claim-state line 12, NFR-1)
HOLDING_MS = 45000  # holding reply due (00-claim-state line 12, FR-11)
HOLDING_TOL_MS = 2000
TASK_DEADLINE_MS = 57850  # task_deadline (00-claim-state line 12)
PEAK_CLOUD, PEAK_LOCAL = 2, 1  # Semaphore(2) cloud, Semaphore(1) local (00-contracts-api line 25)
RSS_FLAG_MB, RSS_FAIL_MB = 665, 850  # 03-w3 §5 U3.13-14
NOT_COUNTED = ("busy", "skipped")
FINAL_STATES = ("DONE", "ASKED")
HOLDING_REF = re.compile(r"Q-[0-9]{3}")
MIB = 1048576
GATES = ("permits", "fail_fast", "reply_60s", "holding_45s", "claim_lease", "rss")
DEFECT_IDS = range(560, 570)


def epoch_ms(iso):
    t = datetime.datetime.fromisoformat(iso.replace("Z", "+00:00"))
    return int(round(t.timestamp() * 1000))


def load(path, default):
    if not os.path.exists(path):
        return default
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def kv(path):
    out = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            k, _, v = line.rstrip("\n").partition("=")
            out[k] = v
    return out


def payload(msg_id, chat_jid, sender, text):
    now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    body = {"event": "message", "chat_id": chat_jid, "sender_id": sender, "pushname": "C4 bench",
            "timestamp": now, "message": {"id": msg_id, "text": text, "replied_id": "", "is_edited": False}}
    print(json.dumps({"payload": body}))


def messages(work):
    out = []
    with open(os.path.join(work, "messages.tsv"), encoding="utf-8") as f:
        for line in f:
            msg_id, case = line.rstrip("\n").split("\t")
            hook = load(os.path.join(work, "hook-%s.json" % msg_id), {})
            t0 = epoch_ms(hook["t0"]) if "t0" in hook else None
            out.append({"msg_id": msg_id, "case": case, "t0": t0, "bridge_status": hook.get("bridge_status")})
    return out


def t0min(work):
    t0s = [m["t0"] for m in messages(work) if m["case"] == "burst" and m["t0"] is not None]
    if t0s:
        ms = min(t0s)
        t = datetime.datetime.fromtimestamp(ms / 1000, datetime.timezone.utc)
        print(t.strftime("%Y-%m-%dT%H:%M:%S.") + "%03dZ" % (ms % 1000))


def read_attempts(work):
    """Attempt records grouped by claim key, ordered by start_ms when every record has one."""
    recs = []
    jl = os.path.join(work, "attempts.jsonl")
    if os.path.exists(jl):
        with open(jl, encoding="utf-8") as f:
            recs = [json.loads(line) for line in f if line.strip()]
    else:
        recs = load(os.path.join(work, "attempts.json"), [])
    by_key = {}
    for r in recs:
        a = {"claim_key": r["claim_key"], "attempt_id": r.get("attempt_id"), "provider": r["provider"],
             "outcome": r["outcome"], "start_ms": r.get("start_ms"), "ms": int(r["ms"]),
             "queue_ms": int(r["queue_ms"])}
        by_key.setdefault(a["claim_key"], []).append(a)
    for key, group in by_key.items():
        if all(type(a["start_ms"]) is int for a in group):
            group.sort(key=lambda a: a["start_ms"])
    return by_key


def peak(intervals):
    ev = []
    for start, ms in intervals:
        ev.append((start, 1))
        ev.append((start + ms, -1))
    ev.sort()  # an end (-1) sorts before a start (+1) at the same ms: [start, start + ms)
    cur = best = 0
    for _, d in ev:
        cur += d
        best = max(best, cur)
    return best


def rss_samples(work):
    txt = os.path.join(work, "rss.txt")
    if os.path.exists(txt):
        with open(txt, encoding="utf-8") as f:
            return [int(line) for line in (x.strip() for x in f) if line.isdigit()]
    return [int(b) for b in load(os.path.join(work, "rss.json"), [])]


DEFECTS = {
    "permits_unverifiable": dict(
        fr="FR-120", test="AT-FR-120-a", owner="M35", files="contracts/sql/0013_setting_metric.sql",
        hot="no", sev="S2",
        symptom="ai_attempt has no start time, so concurrent cloud/local permits cannot be measured in the C4 burst",
        expected="per-attempt start time so peak cloud <= 2 and local <= 1 is verifiable (03-w3 §3 U3.14)"),
    "permits": dict(
        fr="FR-120", test="AT-FR-120-a", owner="M29", files="toolaah-ai-adapter/", hot="no", sev="S1 gate",
        symptom="more concurrent provider attempts than the permits allow in the C4 burst",
        expected="cloud Semaphore(2), local Semaphore(1) (00-contracts-api line 25)"),
    "fail_fast": dict(
        fr="FR-120", test="AT-FR-120-a", owner="M29", files="toolaah-ai-adapter/", hot="no", sev="S1 gate",
        symptom="queue wait over the step budget or a busy step with no fall-through in the C4 burst",
        expected="no waiters past left - 1.0 s; busy counts as done and the chain moves on (00-contracts-api line 25)"),
    "reply_60s": dict(
        fr="NFR-1", test="AT-NFR-1-a", owner="M24", files="crates/toolaah-wa-flow/", hot="yes", sev="S1 gate",
        symptom="a C4 burst message got no final reply, more than one, or one at or after 60 s",
        expected="exactly one final reply < 60 s per message (00-claim-state line 12)"),
    "holding_45s": dict(
        fr="FR-11", test="AT-FR-11-a", owner="M37", files="crates/toolaah-core-bin/src/workers/holding.rs",
        hot="no", sev="S1 gate",
        symptom="holding reply missing, early, late, without Q-nnn, or sent for a message done before 45 s",
        expected="one holding reply with Q-nnn at t0 + 45 s only while IN_PROGRESS (00-claim-state lines 12, 32)"),
    "claim_lease": dict(
        fr="NFR-1", test="AT-NFR-1-a", owner="M03", files="crates/toolaah-idem/", hot="yes", sev="S1 gate",
        symptom="a C4 claim ended not DONE/ASKED, was taken over, or an attempt ran past task_deadline",
        expected="DONE or ASKED, attempt_id = attempts = 1, attempts end by t0 + 57.85 s (03-w3 §4)"),
    "rss": dict(
        fr="NFR-19", test="AT-NFR-1-a", owner="M37", files="crates/toolaah-core-bin/", hot="no", sev="S2",
        symptom="core RSS reached the 850 MB alarm, or no RSS sample, during the C4 burst",
        expected="core RSS < 850 MB alarm, <= 665 MB steady (03-w3 §5 U3.13-14)"),
}


def write_defects(ddir, keys):
    """One D-56x file per failed gate, skipping one already filed with the same test and symptom."""
    os.makedirs(ddir, exist_ok=True)
    existing = {}
    for n in DEFECT_IDS:
        p = os.path.join(ddir, "D-%d.md" % n)
        if os.path.exists(p):
            with open(p, encoding="utf-8") as f:
                existing[n] = f.read()
    for key in keys:
        d = DEFECTS[key]
        body = ("id: D-{n}   found_by: U3.14   fr: {fr}   test: {test}\n"
                "owner_module: {owner}   files: {files}   hot_path: {hot}\n"
                "symptom: {symptom}\n"
                "expected: {expected}   severity: {sev}\n"
                "status: open\n")
        marker = "symptom: %s\n" % d["symptom"]
        if any(marker in text for text in existing.values()):
            print("c4: defect for %s already filed in %s" % (key, ddir))
            continue
        free = [n for n in DEFECT_IDS if n not in existing]
        if not free:
            print("c4: no free D-56x id left for %s" % key)
            continue
        text = body.format(n=free[0], **d)
        with open(os.path.join(ddir, "D-%d.md" % free[0]), "w", encoding="utf-8") as f:
            f.write(text)
        existing[free[0]] = text
        print("c4: wrote %s/D-%d.md (%s)" % (ddir, free[0], key))


def analyse(work, summary_path):
    meta = kv(os.path.join(work, "meta.txt"))
    cloud = set(p for p in meta["cloud_providers"].split(",") if p)
    local = set(p for p in meta["local_providers"].split(",") if p)
    msgs = messages(work)
    sends = load(os.path.join(work, "sends.json"), [])
    claims = {c["key"]: c for c in load(os.path.join(work, "claims.json"), [])}
    outbox = {}
    for r in load(os.path.join(work, "outbox.json"), []):
        if r.get("kind") == "holding":
            outbox.setdefault(r.get("claim_key"), []).append(r.get("text"))
    attempts = read_attempts(work)
    reasons = {g: [] for g in GATES}

    burst_t0 = [m["t0"] for m in msgs if m["case"] == "burst" and m["t0"] is not None]
    base = min(burst_t0) if burst_t0 else None
    spread = max(burst_t0) - min(burst_t0) if burst_t0 else None
    print("c4: burst t0 spread %s ms" % spread)

    out_msgs = []
    for m in msgs:
        mid, t0 = m["msg_id"], m["t0"]
        status = m["bridge_status"]
        if not (type(status) is int and 200 <= status < 300):
            reasons["reply_60s"].append("%s: bridge_status %s, not re-sent" % (mid, status))
        holding_texts = list(outbox.get(mid, []))
        finals, holds = [], []
        for s in sends:
            f = s.get("fields", {})
            if f.get("reply_message_id") != mid or t0 is None:
                continue
            at = epoch_ms(s["received_at"]) - t0
            text = f.get("message", "")
            if text in holding_texts:
                holding_texts.remove(text)
                holds.append((at, text))
            else:
                finals.append(at)
        finals.sort()
        holds.sort()
        steps = attempts.get(mid, [])
        ok = [a["provider"] for a in steps if a["outcome"] == "ok"]
        claim = claims.get(mid)
        entry = {
            "msg_id": mid,
            "case": m["case"],
            "provider": ok[-1] if ok else ("ask" if finals else None),
            "steps": [{"provider": a["provider"], "outcome": a["outcome"], "ms": a["ms"],
                       "queue_ms": a["queue_ms"]} for a in steps],
            "queue_ms_total": sum(a["queue_ms"] for a in steps),
            "reply_ms": finals[0] if finals else None,
            "final_replies": len(finals),
            "holding_sent": len(holds),
            "holding_ms": holds[0][0] if holds else None,
            "claim_state": claim["state"] if claim else None,
            "attempt_id": claim["attempt_id"] if claim else None,
        }
        out_msgs.append(entry)
        print("c4: msg %s %s provider=%s reply_ms=%s final=%d holding=%d holding_ms=%s claim=%s/%s queue_ms=%d"
              % (mid, m["case"], entry["provider"], entry["reply_ms"], len(finals), len(holds),
                 entry["holding_ms"], entry["claim_state"], entry["attempt_id"], entry["queue_ms_total"]))

        # reply_60s (AT-NFR-1-a)
        if len(finals) != 1:
            reasons["reply_60s"].append("%s: %d final replies" % (mid, len(finals)))
        elif finals[0] >= REPLY_MAX_MS:
            reasons["reply_60s"].append("%s: final reply at %d ms" % (mid, finals[0]))

        # holding_45s (AT-FR-11-a)
        final = finals[0] if finals else None
        if final is not None and final >= HOLDING_MS:
            if len(holds) != 1:
                reasons["holding_45s"].append("%s: final at %d ms with %d holding replies" % (mid, final, len(holds)))
            else:
                at, text = holds[0]
                if abs(at - HOLDING_MS) > HOLDING_TOL_MS:
                    reasons["holding_45s"].append("%s: holding at %d ms" % (mid, at))
                if not HOLDING_REF.search(text):
                    reasons["holding_45s"].append("%s: holding reply has no Q-nnn" % mid)
                if at >= final:
                    reasons["holding_45s"].append("%s: holding not before the final reply" % mid)
        elif final is not None and holds:
            reasons["holding_45s"].append("%s: holding sent for a message done at %d ms" % (mid, final))
        elif final is None and holds:
            if len(holds) > 1 or abs(holds[0][0] - HOLDING_MS) > HOLDING_TOL_MS:
                reasons["holding_45s"].append("%s: holding replies %s ms with no final reply"
                                              % (mid, [h[0] for h in holds]))

        # claim_lease (03-w3 §4)
        if claim is None:
            reasons["claim_lease"].append("%s: no msg_claim row" % mid)
        else:
            if claim["state"] not in FINAL_STATES:
                reasons["claim_lease"].append("%s: claim state %s" % (mid, claim["state"]))
            if claim["attempt_id"] != 1 or claim["attempts"] != 1:
                reasons["claim_lease"].append("%s: attempt_id %s, attempts %s (take-over)"
                                              % (mid, claim["attempt_id"], claim["attempts"]))
        if t0 is not None and base is not None:
            for a in steps:
                if type(a["start_ms"]) is int and a["start_ms"] + a["ms"] > t0 - base + TASK_DEADLINE_MS:
                    reasons["claim_lease"].append("%s: %s attempt ends at %d ms, past t0 + %d ms"
                                                  % (mid, a["provider"], a["start_ms"] + a["ms"] - (t0 - base),
                                                     TASK_DEADLINE_MS))

    # permits and fail_fast (AT-FR-120-a)
    keys = [m["msg_id"] for m in msgs]
    all_steps = [a for k in keys for a in attempts.get(k, [])]
    counted = [a for a in all_steps if a["outcome"] not in NOT_COUNTED]
    verifiable = all(type(a["start_ms"]) is int for a in counted)
    unknown = sorted(set(a["provider"] for a in all_steps) - cloud - local)
    if unknown:
        reasons["permits"].append("providers in neither pool: %s" % ",".join(unknown))
        reasons["fail_fast"].append("providers in neither pool: %s" % ",".join(unknown))
    if not counted:
        reasons["permits"].append("no counted attempt records")
    peak_cloud = peak_local = 0
    if verifiable:
        peak_cloud = peak([(a["start_ms"], a["ms"]) for a in counted if a["provider"] in cloud])
        peak_local = peak([(a["start_ms"], a["ms"]) for a in counted if a["provider"] in local])
        if peak_cloud > PEAK_CLOUD:
            reasons["permits"].append("peak cloud %d > %d" % (peak_cloud, PEAK_CLOUD))
        if peak_local > PEAK_LOCAL:
            reasons["permits"].append("peak local %d > %d" % (peak_local, PEAK_LOCAL))
    else:
        reasons["permits"].append("attempt records have no start_ms; permits not verifiable")
    print("c4: peak cloud %d (limit %d), peak local %d (limit %d), permits verifiable: %s"
          % (peak_cloud, PEAK_CLOUD, peak_local, PEAK_LOCAL, "yes" if verifiable else "no"))
    busy = 0
    final_count = {e["msg_id"]: e["final_replies"] for e in out_msgs}
    for k in keys:
        steps = attempts.get(k, [])
        for i, a in enumerate(steps):
            bound = CLOUD_WINDOW_MS if a["provider"] in cloud else LOCAL_BOUND_MS if a["provider"] in local else None
            if bound is not None and a["queue_ms"] >= bound:
                reasons["fail_fast"].append("%s: %s queue_ms %d >= %d" % (k, a["provider"], a["queue_ms"], bound))
            if a["outcome"] == "busy":
                busy += 1
                if i == len(steps) - 1 and not final_count.get(k):
                    reasons["fail_fast"].append("%s: %s busy with no later step and no reply" % (k, a["provider"]))
    print("c4: busy %d (exercised: %s)" % (busy, "yes" if busy else "no"))

    holding_exercised = any(e["reply_ms"] is not None and e["reply_ms"] >= HOLDING_MS for e in out_msgs)
    if not holding_exercised:  # the last holding reason; the defect check below counts on it
        reasons["holding_45s"].append("no message crossed 45 s (%s)" % meta.get("slow", ""))

    # rss
    samples = rss_samples(work)
    peak_mb = round(max(samples) / MIB, 1) if samples else None
    print("c4: core RSS peak %s MB (%d samples, %s)" % (peak_mb, len(samples), meta.get("rss_from", "")))
    rss_flag = peak_mb is not None and peak_mb > RSS_FLAG_MB
    if rss_flag:
        print("FLAG Lakshmana: core RSS peak %.0f MB > %d MB" % (peak_mb, RSS_FLAG_MB))
    if peak_mb is None:
        reasons["rss"].append("no RSS samples")
    elif peak_mb >= RSS_FAIL_MB:
        reasons["rss"].append("peak %s MB >= %d MB" % (peak_mb, RSS_FAIL_MB))

    gates = {g: not reasons[g] for g in GATES}
    for g in GATES:
        print("c4: gate %s %s%s" % (g, "PASS" if gates[g] else "FAIL",
                                    (": " + "; ".join(reasons[g])) if reasons[g] else ""))
    source = meta["source"]
    summary = {
        "unit": "U3.14",
        "commit": meta["commit"],
        "image_digests": [d for d in meta["image_digests"].split(" ") if d],
        "source": source,
        "pass": source == "live" and all(gates.values()),
        "numbers": {
            "t0_spread_ms": spread,
            "messages": out_msgs,
            "peak_cloud": peak_cloud,
            "peak_local": peak_local,
            "permits_verifiable": verifiable,
            "busy_count": busy,
            "busy_exercised": busy > 0,
            "holding_exercised": holding_exercised,
            "rss_peak_mb": peak_mb,
            "rss_flag": rss_flag,
            "gates": gates,
        },
    }
    tmp = summary_path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(summary, f, indent=2)
        f.write("\n")
    os.replace(tmp, summary_path)
    print("c4: summary %s source=%s pass=%s" % (summary_path, source, str(summary["pass"]).lower()))

    if meta.get("write_defects") == "1":
        # A gap in the run itself (no slow case, no attempt records) is an operator
        # follow-up, not a product defect.
        found = []
        if not verifiable:
            found.append("permits_unverifiable")
        elif peak_cloud > PEAK_CLOUD or peak_local > PEAK_LOCAL:
            found.append("permits")
        found += [g for g in ("fail_fast", "reply_60s", "claim_lease", "rss") if not gates[g]]
        if len(reasons["holding_45s"]) > (0 if holding_exercised else 1):
            found.append("holding_45s")
        if found:
            write_defects(meta["defects_dir"], found)
    return 0 if all(gates.values()) else 1


def main():
    cmd = sys.argv[1]
    if cmd == "payload":
        payload(*sys.argv[2:6])
        return 0
    if cmd == "t0min":
        t0min(sys.argv[2])
        return 0
    if cmd == "analyse":
        return analyse(sys.argv[2], sys.argv[3])
    print("c4.py: unknown command %s" % cmd, file=sys.stderr)
    return 2


sys.exit(main())
