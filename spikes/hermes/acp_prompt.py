# Phase 3 사전 검증(Hermes): Hermes ACP에 지시를 한 번 보내 이벤트(session/update)와 승인 요청(session/request_permission) 흐름을 확인한다.
# 모델은 Hermes에 설정된 로컬 모델을 그대로 쓴다 (세션 생성 응답의 현재 모델을 출력해 확인).
# 사용법: python acp_prompt.py <출력 파일> <reject|allow> <프롬프트>
import json, shutil, subprocess, sys, threading, time, os

out_path, decision, prompt = sys.argv[1], sys.argv[2], sys.argv[3]
p = subprocess.Popen([shutil.which("hermes"), "acp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.DEVNULL, text=True, encoding="utf-8", cwd=os.getcwd())
log = open(out_path, "w", encoding="utf-8")
lock = threading.Lock()

# 한 줄 JSON을 보낸다
def send(msg):
    with lock:
        p.stdin.write(json.dumps(msg) + "\n"); p.stdin.flush()

responses = {}
updates = {}

# 서버 메시지를 읽어 응답은 저장하고, 승인 요청에는 바로 답한다
def reader():
    for line in p.stdout:
        log.write(line); log.flush()
        try:
            d = json.loads(line)
        except Exception:
            continue
        if d.get("method") == "session/request_permission":
            opts = d["params"].get("options", [])
            print("PERMISSION_REQUEST:", json.dumps(d["params"], ensure_ascii=False)[:700])
            want = "allow" if decision == "allow" else "reject"
            pick = next((o for o in opts if o.get("kind", "").startswith(want)), opts[0] if opts else None)
            send({"jsonrpc": "2.0", "id": d["id"], "result": {"outcome": {"outcome": "selected", "optionId": pick["optionId"]}}})
            print("  -> answered:", pick["optionId"])
        elif d.get("method") == "session/update":
            kind = d["params"]["update"].get("sessionUpdate")
            updates[kind] = updates.get(kind, 0) + 1
        elif "id" in d and "method" not in d:
            responses[d["id"]] = d
threading.Thread(target=reader, daemon=True).start()

# 응답을 기다린다
def wait(id_, timeout):
    end = time.time() + timeout
    while time.time() < end:
        if id_ in responses:
            return responses[id_]
        time.sleep(0.1)
    return None

send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1,
      "clientCapabilities": {"fs": {"readTextFile": False, "writeTextFile": False}, "terminal": False}}})
wait(1, 60)
send({"jsonrpc": "2.0", "id": 2, "method": "session/new", "params": {"cwd": os.getcwd(), "mcpServers": []}})
r = wait(2, 60)
sid = r["result"]["sessionId"]
model = next((o["currentValue"] for o in r["result"].get("configOptions", []) if o.get("category") == "model"), None)
mode = next((o["currentValue"] for o in r["result"].get("configOptions", []) if o.get("id") == "edit_approval_policy"), None)
print("SESSION:", sid, "model=", model, "edit_policy=", mode)
if not str(model).startswith("llamacpp:"):
    print("로컬 모델이 아니어서 중단"); p.kill(); sys.exit(1)
t0 = time.time()
send({"jsonrpc": "2.0", "id": 3, "method": "session/prompt", "params": {"sessionId": sid, "prompt": [{"type": "text", "text": prompt}]}})
r = wait(3, 240)
print("PROMPT_RESULT:", json.dumps(r, ensure_ascii=False)[:500], f"({time.time()-t0:.1f}s)")
print("UPDATE_KINDS:", updates)
p.stdin.close()
try:
    p.wait(timeout=10)
except Exception:
    p.kill()
