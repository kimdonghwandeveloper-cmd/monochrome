# Phase 3 사전 검증(Hermes): Hermes ACP 서버에 initialize(와 선택적으로 session/new)만 보내 지원 기능을 확인하는 스크립트.
# 모델을 부르는 session/prompt는 보내지 않는다.
# 사용법: python acp_probe.py <출력 파일> [new]
import json, shutil, subprocess, sys, threading, time, os

out_path = sys.argv[1]
do_new = len(sys.argv) > 2 and sys.argv[2] == "new"
p = subprocess.Popen([shutil.which("hermes"), "acp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.PIPE, text=True, encoding="utf-8", cwd=os.getcwd())
lines = []

# stdout을 읽어 목록에 모은다 (JSON-RPC 응답과 알림)
def reader():
    for line in p.stdout:
        lines.append(line)
threading.Thread(target=reader, daemon=True).start()

# 요청 하나를 보낸다
def send(msg):
    p.stdin.write(json.dumps(msg) + "\n"); p.stdin.flush()

# 지정 id의 응답을 기다린다
def wait(id_, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        for l in list(lines):
            try:
                d = json.loads(l)
            except Exception:
                continue
            if d.get("id") == id_ and "method" not in d:
                return d
        time.sleep(0.1)
    return None

send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
    "protocolVersion": 1,
    "clientCapabilities": {"fs": {"readTextFile": False, "writeTextFile": False}, "terminal": False},
    "clientInfo": {"name": "monochrome-probe", "version": "0.0.1"}}})
r = wait(1)
print("INITIALIZE:", json.dumps(r, ensure_ascii=False)[:2500])
if do_new and r:
    send({"jsonrpc": "2.0", "id": 2, "method": "session/new", "params": {"cwd": os.getcwd(), "mcpServers": []}})
    r2 = wait(2)
    print("SESSION_NEW:", json.dumps(r2, ensure_ascii=False)[:2500])
p.stdin.close()
try:
    p.wait(timeout=10)
except Exception:
    p.kill()
err = p.stderr.read()
open(out_path, "w", encoding="utf-8").write("".join(lines) + "\n--- stderr ---\n" + err)
print("STDERR_TAIL:", err[-600:])
