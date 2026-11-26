# Phase 1-2 / 1-3 스파이크: Codex app-server(stdio JSON-RPC)에서 사용량 조회와 승인 요청 흐름을 확인하는 스크립트
# 사용법: python codex_appserver.py <출력 jsonl 경로> <accept|decline|skip>  (현재 폴더에서 실행)
import json, os, subprocess, sys, shutil, time

out_path = sys.argv[1]
decision = sys.argv[2] if len(sys.argv) > 2 else "decline"
cwd = os.getcwd()
p = subprocess.Popen([shutil.which("codex"), "app-server"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.DEVNULL, text=True, encoding="utf-8", cwd=cwd)
log = open(out_path, "w", encoding="utf-8")
next_id = [0]

# 요청을 한 줄 JSON으로 보내고 요청 id를 돌려준다
def request(method, params=None):
    next_id[0] += 1
    msg = {"id": next_id[0], "method": method}
    if params is not None:
        msg["params"] = params
    p.stdin.write(json.dumps(msg) + "\n"); p.stdin.flush()
    return next_id[0]

# 응답이나 알림을 그대로 보낸다
def send(msg):
    p.stdin.write(json.dumps(msg) + "\n"); p.stdin.flush()

# 지정한 id의 응답이 올 때까지 읽으면서, 서버가 보낸 요청(승인 요청)에 답한다
def wait_for(pred, timeout=150):
    end = time.time() + timeout
    while time.time() < end:
        line = p.stdout.readline()
        if not line:
            return None
        log.write(line)
        d = json.loads(line)
        if "method" in d and "id" in d:
            print("SERVER_REQUEST:", d["method"], json.dumps(d.get("params"))[:500])
            send({"id": d["id"], "result": {"decision": decision}})
            print("  -> answered:", decision)
        if pred(d):
            return d
    return None

i = request("initialize", {"clientInfo": {"name": "monochrome-spike", "title": "Monochrome Spike", "version": "0.0.1"}})
r = wait_for(lambda d: d.get("id") == i and "method" not in d)
print("INIT:", json.dumps(r)[:300])
send({"method": "initialized"})

i = request("account/rateLimits/read")
r = wait_for(lambda d: d.get("id") == i and "method" not in d)
print("RATE_LIMITS:", json.dumps(r)[:1500])

if decision != "skip":
    i = request("thread/start", {"cwd": cwd, "approvalPolicy": "untrusted", "sandbox": "read-only"})
    r = wait_for(lambda d: d.get("id") == i and "method" not in d)
    print("THREAD:", json.dumps(r)[:300])
    tid = r["result"]["thread"]["id"]
    i = request("turn/start", {"threadId": tid, "input": [{"type": "text", "text": "Create a file named appserver_test.txt containing OK using a shell command. Reply WRITTEN or DENIED."}]})
    r = wait_for(lambda d: d.get("method") == "turn/completed")
    print("TURN_COMPLETED:", json.dumps(r)[:400])

p.stdin.close()
try:
    p.wait(timeout=15)
except Exception:
    p.kill()
log.close()
