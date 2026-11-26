# Phase 1-6 스파이크: 훅 명령으로 실행되어 받은 내용(stdin 또는 마지막 인자)을 로컬 HTTP 수신기로 전달
# 사용법: python hook_forward.py <URL> [JSON 문자열]
import sys, urllib.request

url = sys.argv[1]
# Codex notify는 JSON을 마지막 인자로 넘기고, 훅은 stdin으로 넘긴다
data = sys.argv[2] if len(sys.argv) > 2 else sys.stdin.read()
req = urllib.request.Request(url, data=data.encode("utf-8"), headers={"Content-Type": "application/json"})
urllib.request.urlopen(req, timeout=5).read()
