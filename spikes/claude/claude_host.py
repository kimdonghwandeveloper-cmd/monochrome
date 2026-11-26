# Phase 1-1 스파이크: stream-json 입력 모드에서 권한 요청(control_request)을 받아 승인/거부하는 스크립트
# 사용법: python claude_host.py <출력 jsonl 경로> <allow|deny>  (현재 폴더에서 실행)
import json, os, subprocess, sys, shutil

out_path = sys.argv[1]
decision = sys.argv[2] if len(sys.argv) > 2 else "deny"
exe = shutil.which("claude")
p = subprocess.Popen(
    [exe, "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
     "--model", "haiku", "--setting-sources", "project", "--permission-mode", "manual", "--permission-prompt-tool", "stdio"],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8",
    cwd=os.getcwd())

# 사용자 메시지를 한 줄 JSON으로 보낸다
def send(obj):
    p.stdin.write(json.dumps(obj) + "\n"); p.stdin.flush()

send({"type": "user", "message": {"role": "user", "content": "Use the Write tool to create the file approval_test.txt containing OK. Then reply WRITTEN or DENIED."}})

with open(out_path, "w", encoding="utf-8") as f:
    for line in p.stdout:
        f.write(line)
        d = json.loads(line)
        if d.get("type") == "control_request":
            req = d["request"]
            print("CONTROL_REQUEST:", json.dumps(req)[:400])
            if decision == "allow":
                resp = {"behavior": "allow", "updatedInput": req.get("input", {})}
            else:
                resp = {"behavior": "deny", "message": "spike: denied by host"}
            send({"type": "control_response", "response": {"subtype": "success", "request_id": d["request_id"], "response": resp}})
        if d.get("type") == "result":
            print("RESULT:", d.get("subtype"), d.get("result"), "denials=", d.get("permission_denials"))
            p.stdin.close()
            break
p.wait(timeout=60)
print("exit", p.returncode, p.stderr.read()[:500])
