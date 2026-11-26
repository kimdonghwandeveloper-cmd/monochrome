# Phase 1-6 스파이크: 훅 이벤트를 받는 로컬 HTTP 수신기 (받은 요청을 한 줄 JSON으로 파일에 기록)
# 사용법: python hook_receiver.py <포트> <기록 파일 경로>
import json, sys, time
from http.server import BaseHTTPRequestHandler, HTTPServer

port = int(sys.argv[1])
log_path = sys.argv[2]

class Handler(BaseHTTPRequestHandler):
    # POST 본문을 읽어 경로와 함께 기록하고 빈 JSON으로 응답한다
    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(n).decode("utf-8", "replace")
        with open(log_path, "a", encoding="utf-8") as f:
            f.write(json.dumps({"t": time.time(), "path": self.path, "body": body}) + "\n")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b"{}")

    # 기본 접근 로그 출력을 끈다
    def log_message(self, *a):
        pass

HTTPServer(("127.0.0.1", port), Handler).serve_forever()
