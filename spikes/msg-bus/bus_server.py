# Phase 1-5 스파이크: 에이전트 간 메시지를 SQLite에 저장하는 최소 MCP 서버 (stdio, 외부 의존성 없음)
# 사용법: python bus_server.py <에이전트 이름> <sqlite 파일 경로>
import json
import sqlite3
import sys
import time

AGENT = sys.argv[1]
DB_PATH = sys.argv[2]

TOOLS = [
    {
        "name": "send_message",
        "description": "Send a message to another agent by name.",
        "inputSchema": {
            "type": "object",
            "properties": {"to": {"type": "string"}, "body": {"type": "string"}},
            "required": ["to", "body"],
        },
    },
    {
        "name": "read_inbox",
        "description": "Read and mark as read all unread messages addressed to you.",
        "inputSchema": {"type": "object", "properties": {}},
    },
]


# 메시지 테이블이 없으면 만들고 연결을 돌려준다
def open_db():
    db = sqlite3.connect(DB_PATH, timeout=10)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute(
        "CREATE TABLE IF NOT EXISTS messages ("
        "id INTEGER PRIMARY KEY AUTOINCREMENT, sender TEXT, recipient TEXT, "
        "body TEXT, created_at REAL, read_at REAL)"
    )
    db.commit()
    return db


# 받는 사람 앞으로 메시지 한 건을 저장하고 메시지 id를 돌려준다
def send_message(db, to, body):
    cur = db.execute(
        "INSERT INTO messages (sender, recipient, body, created_at) VALUES (?, ?, ?, ?)",
        (AGENT, to, body, time.time()),
    )
    db.commit()
    return cur.lastrowid


# 이 에이전트의 읽지 않은 메시지를 모두 가져오고 읽음 처리한다
def read_inbox(db):
    rows = db.execute(
        "SELECT id, sender, body FROM messages WHERE recipient = ? AND read_at IS NULL ORDER BY id",
        (AGENT,),
    ).fetchall()
    db.executemany("UPDATE messages SET read_at = ? WHERE id = ?", [(time.time(), r[0]) for r in rows])
    db.commit()
    return [{"id": r[0], "from": r[1], "body": r[2]} for r in rows]


# 도구 호출 하나를 실행하고 MCP 결과(content 배열)를 만든다
def call_tool(db, name, args):
    if name == "send_message":
        msg_id = send_message(db, args["to"], args["body"])
        text = json.dumps({"ok": True, "id": msg_id})
    elif name == "read_inbox":
        text = json.dumps({"messages": read_inbox(db)})
    else:
        return {"content": [{"type": "text", "text": "unknown tool: " + name}], "isError": True}
    return {"content": [{"type": "text", "text": text}]}


# JSON-RPC 요청 하나를 처리해 응답 객체를 돌려준다 (알림이면 None)
def handle(db, req):
    method = req.get("method")
    if "id" not in req:
        return None
    if method == "initialize":
        result = {
            "protocolVersion": req.get("params", {}).get("protocolVersion", "2024-11-05"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "monochrome-bus-spike", "version": "0.0.1"},
        }
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        params = req.get("params", {})
        result = call_tool(db, params.get("name"), params.get("arguments") or {})
    elif method == "ping":
        result = {}
    else:
        return {"jsonrpc": "2.0", "id": req["id"], "error": {"code": -32601, "message": "method not found"}}
    return {"jsonrpc": "2.0", "id": req["id"], "result": result}


# stdin에서 한 줄씩 요청을 읽어 처리하고 stdout으로 응답한다
def main():
    db = open_db()
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        resp = handle(db, json.loads(line))
        if resp is not None:
            sys.stdout.write(json.dumps(resp) + "\n")
            sys.stdout.flush()


if __name__ == "__main__":
    main()
