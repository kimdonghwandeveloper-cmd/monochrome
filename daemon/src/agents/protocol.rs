//! CLI 출력 → 공통 이벤트. 입력과 승인 응답도 동일 어댑터에서 만든다.
use monochrome_shared::*;
use serde_json::{Value, json};
use std::collections::HashMap;

/// 실행 방식에 관계없이 프로세스 입출력을 변환하는 인터페이스
pub trait AgentAdapter: Send {
    /// 프로세스 시작 직후 보낼 프로토콜 메시지를 만든다
    fn initialize(&mut self) -> Vec<Value>;
    /// 지시를 프로토콜 메시지로 바꾼다
    fn message(&mut self, prompt: &str) -> Result<Vec<Value>, String>;
    /// 이미지 미지원 어댑터는 입력을 누락시키지 않고 명시적으로 거부한다.
    fn message_images(
        &mut self,
        prompt: &str,
        images: &[ImageInput],
    ) -> Result<Vec<Value>, String> {
        if !images.is_empty() {
            return Err("이 연결은 이미지 입력을 지원하지 않습니다".into());
        }
        self.message(prompt)
    }
    /// 출력 한 줄을 공통 이벤트와 후속 프로토콜 메시지로 바꾼다
    fn receive(&mut self, value: &Value) -> Result<(Vec<AgentEventBody>, Vec<Value>), String>;
    /// 승인 요청에 대한 응답을 만든다
    fn approval(&mut self, id: &str, allow: bool) -> Result<Value, String>;
    /// 반복 승인을 지원하지 않는 어댑터는 범위 확장 요청을 거부한다.
    fn approval_scoped(&mut self, id: &str, decision: ApprovalDecision) -> Result<Value, String> {
        if decision == ApprovalDecision::AllowSession {
            return Err("이 실행 방식은 세션 승인을 지원하지 않습니다".into());
        }
        self.approval(id, decision.allowed())
    }
    /// 턴 중단 요청. None이면 프로세스 종료와 세션 재개를 사용한다
    fn interrupt(&mut self) -> Option<Value>;
    /// 실행 없이 사용량을 조회할 수 있을 때 요청을 만든다
    fn usage(&mut self) -> Option<Value>;
}

/// Claude의 stream-json 연결과 대기 중인 도구 승인
#[derive(Default)]
pub struct Claude {
    pending: HashMap<String, Value>,
    session: Option<String>,
}
impl Claude {
    /// 빈 승인 목록으로 어댑터를 만든다
    pub fn new() -> Self {
        Self::default()
    }
}
impl AgentAdapter for Claude {
    /// Claude는 별도 초기화 RPC가 없다
    fn initialize(&mut self) -> Vec<Value> {
        vec![]
    }
    /// 새 사용자 입력을 한 줄 stream-json으로 만든다
    fn message(&mut self, prompt: &str) -> Result<Vec<Value>, String> {
        Ok(vec![
            json!({"type":"user","message":{"role":"user","content":prompt}}),
        ])
    }
    /// Claude의 이미지 블록에 텍스트와 실제 이미지 바이트를 함께 전달한다.
    fn message_images(
        &mut self,
        prompt: &str,
        images: &[ImageInput],
    ) -> Result<Vec<Value>, String> {
        if images.is_empty() {
            return self.message(prompt);
        }
        let mut content = vec![json!({"type":"text","text":prompt})];
        content.extend(images.iter().map(|image| {
            json!({
                "type": "image",
                "source": {"type": "base64", "media_type": image.mime, "data": image.data_base64},
            })
        }));
        Ok(vec![
            json!({"type":"user","message":{"role":"user","content":content}}),
        ])
    }
    /// 세션·본문·도구·승인·한도를 공통 이벤트로 읽는다
    fn receive(&mut self, v: &Value) -> Result<(Vec<AgentEventBody>, Vec<Value>), String> {
        let mut out = vec![];
        if let Some(id) = v["session_id"]
            .as_str()
            .filter(|id| self.session.as_deref() != Some(*id))
        {
            self.session = Some(id.into());
            out.push(AgentEventBody::Session {
                external_id: id.into(),
            });
        }
        match v["type"].as_str().unwrap_or("") {
            "assistant" => {
                if let Some(content) = v["message"]["content"].as_array() {
                    for block in content {
                        match block["type"].as_str().unwrap_or("") {
                            "text" => out.push(AgentEventBody::Message {
                                role: "assistant".into(),
                                text: text(&block["text"]),
                            }),
                            "tool_use" => out.push(AgentEventBody::Tool {
                                name: text(&block["name"]),
                                detail: block["input"].to_string(),
                            }),
                            _ => {}
                        }
                    }
                }
            }
            "control_request" => {
                if v["request"]["subtype"] != "can_use_tool" {
                    return Err("지원하지 않는 Claude 제어 요청입니다".into());
                }
                let id = v["request_id"]
                    .as_str()
                    .ok_or("Claude 승인 id 누락")?
                    .to_string();
                self.pending.insert(id.clone(), v["request"].clone());
                out.push(AgentEventBody::Approval {
                    request_id: id,
                    tool: text(&v["request"]["tool_name"]),
                    input_json: v["request"]["input"].to_string(),
                });
            }
            "rate_limit_event" => {
                let info = &v["rate_limit_info"];
                let windows = info["unifiedWindows"]
                    .as_object()
                    .map(|ws| {
                        ws.iter()
                            .filter_map(|(name, w)| {
                                Some(UsageWindow {
                                    label: name.clone(),
                                    window_minutes: match name.as_str() {
                                        "five_hour" => Some(300),
                                        "seven_day" => Some(10080),
                                        _ => None,
                                    },
                                    used_percent: w["utilization"].as_f64()? * 100.,
                                    resets_at_ms: w["resetsAt"].as_i64().map(|t| t * 1000),
                                    source: "claude_stream".into(),
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if !windows.is_empty() {
                    out.push(AgentEventBody::Usage { windows });
                }
            }
            "result" => {
                self.pending.clear();
                if v["is_error"] == true {
                    out.push(AgentEventBody::Error {
                        message: format!("Claude 실행 실패: {} {}", v["result"], v["errors"]),
                    });
                }
                out.push(AgentEventBody::TurnCompleted {
                    failed: v["is_error"].as_bool().unwrap_or(false),
                    usage_json: v["usage"].to_string(),
                });
            }
            _ => {}
        }
        Ok((out, vec![]))
    }
    /// 요청 당시의 입력을 그대로 돌려주며 승인 또는 거부한다
    fn approval(&mut self, id: &str, allow: bool) -> Result<Value, String> {
        let request = self
            .pending
            .remove(id)
            .ok_or("이미 처리되었거나 없는 승인 요청입니다")?;
        let response = if allow {
            json!({"behavior":"allow","updatedInput":request["input"]})
        } else {
            json!({"behavior":"deny","message":"사용자가 거부했습니다"})
        };
        Ok(
            json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":response}}),
        )
    }
    /// 현재 도구만 세션 규칙에 추가하며 사용자 설정 파일에는 저장하지 않는다.
    fn approval_scoped(&mut self, id: &str, decision: ApprovalDecision) -> Result<Value, String> {
        let tool = self
            .pending
            .get(id)
            .and_then(|request| request["tool_name"].as_str())
            .unwrap_or("")
            .to_string();
        if decision == ApprovalDecision::AllowSession && tool.is_empty() {
            return Err("승인할 도구 이름이 없습니다".into());
        }
        let mut value = self.approval(id, decision.allowed())?;
        if decision == ApprovalDecision::AllowSession {
            value["response"]["response"]["updatedPermissions"] = claude_session_permission(&tool);
        }
        Ok(value)
    }
    /// 확인되지 않은 중단 제어 대신 프로세스를 종료한다
    fn interrupt(&mut self) -> Option<Value> {
        None
    }
    /// Claude 한도는 스트림으로만 온다
    fn usage(&mut self) -> Option<Value> {
        None
    }
}

/// Codex app-server의 요청 번호·스레드·턴 상태
pub struct Codex {
    next_id: u32,
    requests: HashMap<u32, String>,
    pending: HashMap<String, Value>,
    settings: AgentSettings,
    thread: Option<String>,
    turn: Option<String>,
    ready: bool,
    queued: Option<String>,
    queued_images: Vec<ImageInput>,
}
impl Codex {
    /// 기존 스레드 id가 있으면 초기화 뒤 resume한다
    pub fn new(settings: AgentSettings, thread: Option<String>) -> Self {
        Self {
            next_id: 0,
            requests: HashMap::new(),
            pending: HashMap::new(),
            settings,
            thread,
            turn: None,
            ready: false,
            queued: None,
            queued_images: vec![],
        }
    }
    /// 응답을 구별할 수 있도록 번호를 붙인다
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        self.requests.insert(self.next_id, method.into());
        json!({"id":self.next_id,"method":method,"params":params})
    }
    /// 준비된 스레드에 새 턴을 시작한다
    fn turn_start(&mut self, prompt: &str) -> Value {
        let mut input = vec![json!({"type":"text","text":prompt})];
        // 보관한 이미지는 이번 턴에만 붙이고 비운다 (다음 턴에 다시 보내지 않는다).
        input.extend(std::mem::take(&mut self.queued_images).iter().map(|image| {
            json!({
                "type": "image",
                "url": format!("data:{};base64,{}", image.mime, image.data_base64),
            })
        }));
        self.rpc("turn/start", json!({"threadId":self.thread,"input":input}))
    }
}
impl AgentAdapter for Codex {
    /// 서버 기능 협상 요청을 보낸다
    fn initialize(&mut self) -> Vec<Value> {
        let client = json!({"name":"monochrome","title":"Monochrome","version":crate::VERSION});
        vec![self.rpc("initialize", json!({"clientInfo": client}))]
    }
    /// 스레드 준비 전 지시는 보관하고 준비 뒤 실행한다
    fn message(&mut self, prompt: &str) -> Result<Vec<Value>, String> {
        if self.ready {
            Ok(vec![self.turn_start(prompt)])
        } else {
            self.queued = Some(prompt.into());
            Ok(vec![])
        }
    }
    /// 스레드 초기화 중인 이미지도 첫 턴까지 보존하고 다음 턴에는 재전송하지 않는다.
    fn message_images(
        &mut self,
        prompt: &str,
        images: &[ImageInput],
    ) -> Result<Vec<Value>, String> {
        self.queued_images = images.to_vec();
        self.message(prompt)
    }
    /// RPC 응답·실행 알림·승인·한도를 처리한다
    fn receive(&mut self, v: &Value) -> Result<(Vec<AgentEventBody>, Vec<Value>), String> {
        let mut out = vec![];
        let mut send = vec![];
        if let Some(method) = v["method"].as_str() {
            let p = &v["params"];
            if !v["id"].is_null() {
                if !matches!(
                    method,
                    "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
                ) {
                    send.push(json!({"id":v["id"],"error":{"code":-32601,"message":"Monochrome에서 지원하지 않는 서버 요청"}}));
                    out.push(AgentEventBody::Error {
                        message: format!("지원하지 않는 Codex 요청: {method}"),
                    });
                } else {
                    let key = v["id"].to_string();
                    self.pending.insert(key.clone(), v.clone());
                    out.push(AgentEventBody::Approval {
                        request_id: key,
                        tool: method.into(),
                        input_json: p.to_string(),
                    });
                }
            } else {
                match method {
                    "turn/started" => self.turn = p["turn"]["id"].as_str().map(String::from),
                    "turn/completed" => {
                        self.turn = None;
                        self.pending.clear();
                        out.push(AgentEventBody::TurnCompleted {
                            failed: p["turn"]["status"] == "failed",
                            usage_json: p["turn"]["error"].to_string(),
                        });
                    }
                    "item/started" | "item/completed" => {
                        let item = &p["item"];
                        match item["type"].as_str().unwrap_or("") {
                            "agentMessage" if method == "item/completed" => {
                                out.push(AgentEventBody::Message {
                                    role: "assistant".into(),
                                    text: text(&item["text"]),
                                })
                            }
                            "commandExecution" | "fileChange" | "mcpToolCall" => {
                                let mut detail = item.to_string();
                                if item["aggregatedOutput"]
                                    .as_str()
                                    .is_some_and(|s| s.contains('\u{fffd}'))
                                {
                                    detail.push_str("\n[CLI가 CP949 출력을 UTF-8로 바꾸며 바이트를 잃었습니다. 원문 복원 불가. PowerShell 명령에서 UTF-8 출력을 사용하세요.]");
                                }
                                out.push(AgentEventBody::Tool {
                                    name: text(&item["type"]),
                                    detail,
                                });
                            }
                            _ => {}
                        }
                    }
                    "account/rateLimits/updated" => out.extend(codex_usage(p)),
                    "thread/tokenUsage/updated" => out.push(AgentEventBody::Tool {
                        name: "token_usage".into(),
                        detail: p["tokenUsage"].to_string(),
                    }),
                    "error" => out.push(AgentEventBody::Error {
                        message: p.to_string(),
                    }),
                    _ => {}
                }
            }
        } else if let Some(id) = v["id"].as_u64() {
            let Some(method) = self.requests.remove(&(id as u32)) else {
                return Ok((out, send));
            };
            if !v["error"].is_null() {
                if method == "account/rateLimits/read" {
                    out.push(AgentEventBody::Error {
                        message: format!("사용량 확인 불가: {}", v["error"]),
                    });
                } else {
                    return Err(format!("Codex {method}: {}", v["error"]));
                }
            } else {
                match method.as_str() {
                    "initialize" => {
                        send.push(json!({"method":"initialized"}));
                        let approval_policy =
                            if self.settings.permission == PermissionMode::ReadOnly {
                                "on-request"
                            } else {
                                "untrusted"
                            };
                        let mut params = json!({
                            "cwd": self.settings.cwd,
                            "approvalPolicy": approval_policy,
                            "sandbox": self.settings.sandbox,
                            "config": {"shell_environment_policy": {"set": {"PYTHONIOENCODING": "utf-8"}}},
                        });
                        if !self.settings.model.is_empty() {
                            params["model"] = json!(self.settings.model);
                        }
                        if !self.settings.role.is_empty() {
                            params["developerInstructions"] = json!(self.settings.role);
                        }
                        let method = if let Some(id) = &self.thread {
                            params["threadId"] = json!(id);
                            "thread/resume"
                        } else {
                            "thread/start"
                        };
                        send.push(self.rpc(method, params));
                        send.push(self.usage().unwrap());
                    }
                    "thread/start" | "thread/resume" => {
                        let id = v["result"]["thread"]["id"]
                            .as_str()
                            .ok_or("Codex 스레드 id 누락")?
                            .to_string();
                        self.thread = Some(id.clone());
                        self.ready = true;
                        out.push(AgentEventBody::Session { external_id: id });
                        if let Some(prompt) = self.queued.take() {
                            send.push(self.turn_start(&prompt));
                        }
                    }
                    "turn/start" => {
                        self.turn = v["result"]["turn"]["id"].as_str().map(String::from)
                    }
                    "account/rateLimits/read" => out.extend(codex_usage(&v["result"])),
                    _ => {}
                }
            }
        }
        Ok((out, send))
    }
    /// JSON-RPC 서버 요청의 원래 id로 응답한다
    fn approval(&mut self, id: &str, allow: bool) -> Result<Value, String> {
        let request = self
            .pending
            .remove(id)
            .ok_or("이미 처리되었거나 없는 승인 요청입니다")?;
        Ok(json!({"id":request["id"],"result":{"decision":if allow{"accept"}else{"decline"}}}))
    }
    /// CLI가 지원하는 경우에만 세션 승인 결정을 전달한다.
    fn approval_scoped(&mut self, id: &str, decision: ApprovalDecision) -> Result<Value, String> {
        let request = self
            .pending
            .get(id)
            .ok_or("이미 처리되었거나 없는 승인 요청입니다")?;
        let params = &request["params"];
        // 일부 요청은 거부(decline) 없이 취소(cancel)만 제공한다. 그때는 거부를 취소로 보낸다.
        let cancel = decision == ApprovalDecision::Deny
            && codex_offers(params, "decline") == Some(false)
            && codex_offers(params, "cancel") == Some(true);
        if decision == ApprovalDecision::AllowSession
            && codex_offers(params, "acceptForSession") == Some(false)
        {
            return Err("CLI가 이 요청의 세션 승인을 제공하지 않습니다".into());
        }
        let mut value = self.approval(id, decision.allowed())?;
        if decision == ApprovalDecision::AllowSession {
            value["result"]["decision"] = json!("acceptForSession");
        }
        if cancel {
            value["result"]["decision"] = json!("cancel");
        }
        Ok(value)
    }
    /// 실행 중인 턴을 중단하며 스레드는 유지한다
    fn interrupt(&mut self) -> Option<Value> {
        let turn = self.turn.clone()?;
        Some(self.rpc(
            "turn/interrupt",
            json!({"threadId":self.thread,"turnId":turn}),
        ))
    }
    /// 모델 실행 없이 계정 한도를 읽는다
    fn usage(&mut self) -> Option<Value> {
        Some(self.rpc("account/rateLimits/read", json!({})))
    }
}

/// Codex 단순 exec 대안. 승인·한도 조회 기능은 제공하지 않는다.
pub struct CodexExec;
impl AgentAdapter for CodexExec {
    /// exec는 인자로 프롬프트를 받는다
    fn initialize(&mut self) -> Vec<Value> {
        vec![]
    }
    /// exec의 다음 입력은 새 프로세스로 보낸다
    fn message(&mut self, _: &str) -> Result<Vec<Value>, String> {
        Ok(vec![])
    }
    /// 단순 실행의 이벤트를 읽는다
    fn receive(&mut self, v: &Value) -> Result<(Vec<AgentEventBody>, Vec<Value>), String> {
        let mut out = vec![];
        match v["type"].as_str().unwrap_or("") {
            "thread.started" => out.push(AgentEventBody::Session {
                external_id: text(&v["thread_id"]),
            }),
            "item.completed" => {
                let i = &v["item"];
                if i["type"] == "agent_message" {
                    out.push(AgentEventBody::Message {
                        role: "assistant".into(),
                        text: text(&i["text"]),
                    });
                } else {
                    out.push(AgentEventBody::Tool {
                        name: text(&i["type"]),
                        detail: i.to_string(),
                    });
                }
            }
            "turn.completed" => out.push(AgentEventBody::TurnCompleted {
                failed: false,
                usage_json: v["usage"].to_string(),
            }),
            "turn.failed" | "error" => return Err(v.to_string()),
            _ => {}
        }
        Ok((out, vec![]))
    }
    /// exec에는 승인 응답 통로가 없다
    fn approval(&mut self, _: &str, _: bool) -> Result<Value, String> {
        Err("exec 모드에는 승인 요청이 없습니다".into())
    }
    /// 프로세스 종료로 중지한다
    fn interrupt(&mut self) -> Option<Value> {
        None
    }
    /// exec에는 사용량 한도 조회 통로가 없다
    fn usage(&mut self) -> Option<Value> {
        None
    }
}

/// JSON 문자열을 표시용 문자열로 읽는다
fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// Codex 승인 요청이 선택지(availableDecisions)를 명시했을 때 해당 결정의 제공 여부를 읽는다.
/// 선택지를 보내지 않은 요청은 None이며, 호출자는 이를 "제한 없음"으로 다룬다.
pub fn codex_offers(params: &Value, decision: &str) -> Option<bool> {
    let choices = params.get("availableDecisions")?;
    Some(
        choices
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == decision)),
    )
}

/// 지정한 Claude 도구를 현재 프로세스 세션에서만 허용하는 규칙을 만든다.
pub fn claude_session_permission(tool: &str) -> Value {
    json!([{"type":"addRules","rules":[{"toolName":tool}],"behavior":"allow","destination":"session"}])
}

/// 계정별 창 길이를 보존하여 Codex 한도를 읽는다
fn codex_usage(v: &Value) -> Vec<AgentEventBody> {
    let limits = &v["rateLimits"];
    let windows = ["primary", "secondary"]
        .into_iter()
        .filter_map(|name| {
            let w = &limits[name];
            Some(UsageWindow {
                label: name.into(),
                window_minutes: w["windowDurationMins"].as_u64().map(|n| n as u32),
                used_percent: w["usedPercent"].as_f64()?,
                resets_at_ms: w["resetsAt"].as_i64().map(|t| t * 1000),
                source: "codex_app_server".into(),
            })
        })
        .collect::<Vec<_>>();
    if windows.is_empty() {
        vec![]
    } else {
        vec![AgentEventBody::Usage { windows }]
    }
}
