#!/usr/bin/env python3
"""fullops 기준표(.fullops/rsi/rubric.toml)의 세는 지표를 기록에서 센다. 읽기만 하고 LLM을 쓰지 않는다.

  python scripts/rsi_score.py <레포 경로>... [--days 30] [--new-since <유닉스 초>] [--sessions <폴더>] [--only 3c,4c] [--also <폴더 이름>]

`--also`는 세션이 돈 작업 폴더의 이름이 레포 이름과 다를 때 더한다(쉼표로 여럿).
첫 레포가 fullops 자신이다(9a·9b·5a를 거기서 잰다). 출력은 `fullops rsi record --score`가 받는 `metrics` 꼴이다.
`--new-since`(새 판이 나온 시각)를 주면 그 뒤의 기록만으로 잰 값을 `fresh`에 따로 넣는다(공식 점수에 섞지 않는다).
대화 글은 옮기지 않고 수만 낸다. 단계가 바뀐 까닭(`cause`·`why`)은 채점하는 세션이 적는다.
"""
import argparse, collections as C, glob, json, os, re, subprocess, sys, time
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor

VERBS = "status|why|lint|done|dispatch|merge|review|route|task|plan|decision|rsi|wait|doc|upgrade|hold|resume|settle|completion|sync|install|doctor|rules|init|mode|migrate|gc"
CALL = re.compile(r'(\S*?)fullops(?:\.exe)?["\']?\s+(?:' + VERBS + r")\b")
PATHY = re.compile(r"workspace|(?:^|\s)[A-Za-z]:?[/\\](?!.*bin[/\\])")
DOC = re.compile(r"\.fullops[/\\](?!docs|archive)")
# 세션 기록에서 세는 줄: 도구 호출, 막힌 결과, 훅 결과
SEEN = re.compile(r'"type":"tool_use"|FullOps\[|"type":"hook_')
CODE = re.compile(r"\.(rs|py|ts|tsx|js|jsx|mjs|cjs|go|css|html|svelte|sh|ps1|sql|toml|ya?ml)$|Dockerfile|Makefile")


def lines(path, only=None):
    """JSON 줄들. 깨진 줄은 None. `only`를 주면 그 글이 든 줄만 푼다."""
    if not os.path.exists(path):
        return
    with open(path, encoding="utf-8", errors="replace") as f:
        for raw in f:
            if only and not only.search(raw):
                continue
            try:
                yield json.loads(raw)
            except ValueError:
                yield None


def git(repo, *args):
    p = subprocess.run(["git", "-C", repo, *args], capture_output=True, check=True)
    return p.stdout.decode("utf-8", "replace")


def shared(repo):
    d = git(repo, "rev-parse", "--path-format=absolute", "--git-common-dir").strip()
    return os.path.join(d, "fullops")


def load(repo):
    d = shared(repo)
    with open(os.path.join(d, "state.json"), encoding="utf-8") as f:
        state = json.load(f)
    archive = [a for a in lines(os.path.join(d, "archive.jsonl")) if a and "key" in a]
    turns = [t for t in lines(os.path.join(d, "turns.jsonl")) if t]
    usage, bad = [], 0
    for f in glob.glob(os.path.join(d, "usage", "*.jsonl")):
        for o in lines(f):
            if o is None:
                bad += 1
            else:
                usage.append(o)
    return dict(repo=repo, state=state, archive=archive, turns=turns, usage=usage, bad=bad)


def landed(r, since, until):
    keys = set()
    for c in r["state"]["completions"] + r["archive"]:
        at = c.get("landed_at") or (c["received_at"] if c.get("direct") else None)
        if at and since <= at <= until:
            keys.add(c["key"])
    return keys


def hands_free(r, since, until):
    """배정부터 병합까지의 구간 수와, 그 사이 사람 입력이 없던 구간 수."""
    human = [t["at"] for t in r["turns"] if t["kind"] in ("human", "human-relay")]
    n = ok = 0
    spans = [(c, r["state"]["dispatches"]) for c in r["state"]["completions"]]
    spans += [(a, a.get("dispatches") or []) for a in r["archive"]]
    for c, dispatches in spans:
        end = c.get("landed_at")
        if not end or c.get("direct") or not since <= end <= until:
            continue
        starts = [d["started_at"] for d in dispatches if d.get("key", c["key"]) == c["key"] and d["started_at"] <= end]
        if starts:
            n += 1
            ok += not any(min(starts) < h <= end for h in human)
    return n, ok


def covered(r, since):
    """기준 브랜치에 들어간 코드 변경 가운데 완료 기록이나 검사 통과 기록이 있는 수."""
    repo, done = r["repo"], [c for c in r["state"]["completions"] + r["archive"] if c.get("sha")]
    keys = {c["key"] for c in done if c.get("key")}
    shas = {c["sha"] for c in done} | {p["sha"] for p in r["state"].get("lint_passes", []) if isinstance(p, dict) and p.get("sha")}
    def ancestors(sha):
        p = subprocess.run(["git", "-C", repo, "rev-list", f"--since={since}", sha], capture_output=True, text=True)
        return p.stdout.split()

    def unit(row):
        """코드가 든 변경이면 기록이 있는지, 아니면 None."""
        sha, parents, subject = row.split("\t", 2)
        if re.match("릴리스: ", subject) or not parents:
            return None
        first = parents.split()[0]
        files = git(repo, "diff", "--name-only", first, sha).splitlines()
        if not any(CODE.search(f) and not f.startswith((".fullops/", ".fullops-squad/", "dist/")) for f in files):
            return None
        text = git(repo, "log", "--format=%H%n%B", f"{first}..{sha}")
        return bool(known & set(text.split())) or any(k in text for k in keys)

    base = "origin/HEAD"
    if subprocess.run(["git", "-C", repo, "rev-parse", "-q", "--verify", base], capture_output=True).returncode:
        base = "origin/main"
    with ThreadPoolExecutor(8) as pool:
        known = {c for found in pool.map(ancestors, shas) for c in found}
        rows = git(repo, "log", "--first-parent", f"--since={since}", "--format=%H%x09%P%x09%s", base).splitlines()
        units = [u for u in pool.map(unit, rows) if u is not None]
    return len(units), sum(units)


def session(job):
    """세션 기록 하나: 도구 호출 수, 절차 호출 수, 훅 성공·실패, 규칙별 막힘 수."""
    path, names, since, until = job
    out, ids, blocks, mine = C.Counter(), {}, C.Counter(), None
    for o in lines(path, SEEN):
        if not o:
            continue
        if mine is None and o.get("cwd"):
            mine = any(n in o["cwd"].lower() for n in names)
        stamp = o.get("timestamp") or ""
        if mine is False or not since <= stamp <= until:
            continue
        kind, body = o.get("type"), (o.get("message") or {}).get("content")
        if kind == "assistant" and isinstance(body, list):
            for c in body:
                if not isinstance(c, dict) or c.get("type") != "tool_use":
                    continue
                out["tools"] += 1
                i = c.get("input") or {}
                cmd, path_ = i.get("command"), str(i.get("file_path") or i.get("path") or "")
                if c["name"] in ("Bash", "PowerShell") and isinstance(cmd, str):
                    called = any(not PATHY.search(m[1]) or "bin" in m[1] for m in CALL.finditer(cmd))
                    out["ours"] += called or bool(DOC.search(cmd))
                    out["rsi"] += bool(called and re.search(r"fullops(?:\.exe)?[\"']?\s+rsi\b", cmd))
                elif DOC.search(path_) or (c["name"] == "Skill" and "fullops" in json.dumps(i)):
                    out["ours"] += 1
        elif kind == "user" and isinstance(body, list):
            for c in body:
                if isinstance(c, dict) and c.get("type") == "tool_result" and c.get("is_error"):
                    m = re.search(r"hook error:.{0,40}?FullOps\[(T-\d+)\]", json.dumps(c.get("content"), ensure_ascii=False)[:500], re.S)
                    if m:
                        blocks[m[1]] += 1
        elif kind == "attachment":
            a = o["attachment"]
            what, who = a.get("type"), str(a.get("command")) + str(a.get("stderr"))
            if "fullops" not in who.lower() and what != "hook_blocking_error":
                continue
            if what == "hook_success":
                out["hook_ok"] += 1
            elif what in ("hook_non_blocking_error", "hook_cancelled"):
                out["hook_bad"] += 1
            elif what == "hook_blocking_error":
                m = re.search(r"FullOps\[([A-Z]-\d+)\]", json.dumps(a, ensure_ascii=False))
                if m:
                    blocks[m[1]] += 1
    out["pairs"], out["repeats"] = len(blocks), sum(v >= 3 for v in blocks.values())
    return out


def sessions(folder, names, since, until):
    iso = lambda t: time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(t))
    # 하위 에이전트의 기록은 주 세션이 아니라 뺀다
    files = [f for f in glob.glob(os.path.join(folder, "**", "*.jsonl"), recursive=True) if "subagents" not in f and os.path.getmtime(f) >= since and any(n in os.path.relpath(f, folder).lower() for n in names)]
    files.sort(key=os.path.getsize, reverse=True)
    total = C.Counter(sessions=len(files))
    with ProcessPoolExecutor(min(6, os.cpu_count() or 1)) as pool:
        for c in pool.map(session, [(f, names, iso(since), iso(until)) for f in files], chunksize=2):
            total.update(c)
    return total


def rust_files(repo):
    """시험 모듈과 시험 도구를 뺀 Rust 줄 수(파일별)."""
    out = {}
    for f in git(repo, "ls-files", "crates/*.rs", "xtask/*.rs").splitlines():
        if "/tests/" in f or f.endswith("tests.rs") or "testkit" in f:
            continue
        with open(os.path.join(repo, f), encoding="utf-8") as h:
            out[f] = len(re.split(r"^#\[cfg\(test\)\]\s*\nmod \w+ \{", h.read(), flags=re.M)[0].splitlines())
    return out


def measure(names, records, since, until, only, folder):
    out, want = {}, lambda k: not only or k in only
    put = lambda k, value, n, text, evidence: out.__setitem__(k, dict(value=round(value, 4), n=n, text=text, evidence=evidence))
    here = "`scripts/rsi_score.py`"
    tasks = sum(len(landed(r, since, until)) for r in records)
    hooks = [o for r in records for o in r["usage"] if "hook" in o and since <= o["t"] <= until]
    if want("1a") and tasks:
        h = sum(t["kind"] in ("human", "human-relay") and since <= t["at"] <= until for r in records for t in r["turns"])
        put("1a", h / tasks, tasks, f"{h}번 ÷ {tasks}과제 = {h / tasks:.2f}", f"{here}: turns.jsonl, state.json, archive.jsonl")
    if want("1b"):
        n, ok = map(sum, zip(*(hands_free(r, since, until) for r in records)))
        if n:
            put("1b", 100 * ok / n, n, f"{n}번 중 {ok}번({100 * ok / n:.0f}%)", f"{here}: 배정 시각~통합 시각 사이의 사람 턴")
    if want("2c"):
        n, ok = map(sum, zip(*(covered(r, since) for r in records)))
        if n:
            put("2c", 100 * ok / n, n, f"코드 변경 {n}개 중 {ok}개({100 * ok / n:.0f}%)", f"{here}: 기준 브랜치 첫 부모 줄기와 완료·검사 기록")
    if want("3c") and tasks:
        n = sum(o.get("v") in ("deny", "block") for o in hooks)
        put("3c", n / tasks, tasks, f"막힘 {n}번 ÷ {tasks}과제 = {n / tasks:.2f}", f"{here}: usage/*.jsonl의 deny·block")
    if want("7b"):
        c = C.Counter(o.get("host") for o in hooks)
        put("7b", len(c), len(hooks), ", ".join(f"{k} {v}번" for k, v in c.most_common()), f"{here}: usage/*.jsonl의 host")
    if want("3b") or want("4c") or want("5b"):
        s = sessions(folder, names, since, until)
        if want("3b") and s["pairs"]:
            put("3b", 100 * s["repeats"] / s["pairs"], s["pairs"], f"{s['pairs']}짝 중 {s['repeats']}짝이 세 번 이상", f"{here}: 세션 기록의 막힘")
        if want("4c") and s["tools"]:
            put("4c", 100 * s["ours"] / s["tools"], s["tools"], f"도구 호출 {s['tools']}번 중 {s['ours']}번({100 * s['ours'] / s['tools']:.1f}%), 그중 rsi {s['rsi']}번", f"{here}: 세션 기록의 도구 호출")
        n, bad = s["hook_ok"] + s["hook_bad"], sum(r["bad"] for r in records)
        if want("5b") and n:
            put("5b", 100 * s["hook_bad"] / n, n, f"훅 {n}번 중 고장 {s['hook_bad']}번, 깨진 기록 줄 {bad}", f"{here}: 세션 기록의 훅 결과, usage/*.jsonl")
            if bad:
                out["5b"]["step"] = 0
    return out


def now_only(repo, records, since, until, only):
    """기간이 아니라 지금 상태를 재는 것."""
    out, want, here = {}, lambda k: not only or k in only, "`scripts/rsi_score.py`"
    if want("5a"):
        p = subprocess.run(["gh", "run", "list", "--limit", "200", "--json", "attempt,conclusion,headSha,name,status"], capture_output=True, text=True, encoding="utf-8", cwd=repo)
        runs = [r for r in json.loads(p.stdout or "[]") if r["name"] == "ci" and r["status"] == "completed"]
        if runs:
            again = [r for r in runs if r["attempt"] > 1 and r["conclusion"] == "success"]
            by = C.defaultdict(set)
            for r in runs:
                by[r["headSha"]].add(r["conclusion"])
            split = sum({"success", "failure"} <= v for v in by.values())
            n = len(again) + split
            out["5a"] = dict(value=round(100 * n / len(runs), 2), n=len(runs), text=f"{len(runs)}번 중 다시 돌려 통과 {len(again)}, 같은 커밋에서 갈림 {split}", evidence=f"{here}: gh run list 최근 200번")
    if want("9a"):
        files = rust_files(repo)
        big, total = {f: n for f, n in files.items() if n > 1000}, sum(files.values())
        out["9a"] = dict(value=round(100 * sum(big.values()) / total, 2), n=len(files), text=f"{total}줄 중 {sum(big.values())}줄이 1,000줄 넘는 파일 {len(big)}개에 있음", evidence=f"{here}: " + ", ".join(sorted(big)))
    if want("9b"):
        with open(os.path.join(repo, "crates/fullops/src/cmd/help.rs"), encoding="utf-8") as f:
            table = f.read().split("USAGE", 1)[1].split("];", 1)[0]
        names = set(re.findall(r'^    \(\s*"([a-z-]+)"', table, re.M)) - {"hook"}
        used = {o["cli"] for r in records for o in r["usage"] if "cli" in o and since <= o["t"] <= until}
        idle = sorted(names - used)
        out["9b"] = dict(value=round(100 * len(idle) / len(names), 2), n=len(names), text=f"{len(names)}개 중 {len(idle)}개: " + ", ".join(idle), evidence=f"{here}: help.rs의 명령표와 usage/*.jsonl")
    return out


def main():
    a = argparse.ArgumentParser()
    a.add_argument("repos", nargs="+")
    a.add_argument("--days", type=int, default=30)
    a.add_argument("--new-since", type=int)
    a.add_argument("--sessions", default=os.path.expanduser("~/.claude/projects"))
    a.add_argument("--only", default="")
    a.add_argument("--also", default="")
    o = a.parse_args()
    until = int(time.time())
    since, only = until - o.days * 86400, set(filter(None, o.only.split(",")))
    records = [load(r) for r in o.repos]
    names = [os.path.basename(os.path.normpath(r)) for r in o.repos] + o.also.split(",")
    names = [n.lower() for n in names if n]
    out = measure(names, records, since, until, only, o.sessions)
    if o.new_since:
        for k, v in measure(names, records, o.new_since, until, only, o.sessions).items():
            if k in out:
                out[k]["fresh"] = v
    out.update(now_only(o.repos[0], records, since, until, only))
    json.dump(dict(sorted(out.items())), sys.stdout, ensure_ascii=False, indent=1)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
