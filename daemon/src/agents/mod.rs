//! 데몬 소유 에이전트 런타임. 각 CLI의 stdin/stdout은 단일 태스크만 다룬다.
pub mod detection;
mod process_group;
pub mod protocol;

use crate::repository::{self, Database, access};
use crate::{
    approvals,
    attachments::{self, AgentPrompt},
    tasks,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use monochrome_shared::*;
use protocol::{AgentAdapter, Claude, Codex, CodexExec};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::ChildStdin,
    sync::{Mutex, broadcast, mpsc, oneshot, watch},
};

/// 에이전트 프로세스에 보내는 명령
enum Control {
    Prompt(AgentPrompt),
    Halt {
        pause: bool,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Approval {
        id: String,
        decision: ApprovalDecision,
        notification_id: i64,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Shutdown(oneshot::Sender<()>),
}

/// 프로세스 통로와 중복 턴 방지 상태
struct Running {
    tx: mpsc::Sender<Control>,
    busy: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

/// HTTP 훅 응답을 기다리는 승인 요청
struct HookPending {
    agent_id: String,
    reply: oneshot::Sender<ApprovalDecision>,
}
type HookWaiters = Arc<Mutex<HashMap<String, HookPending>>>;

/// 자식 프로세스에만 전달할 훅 접속 정보
#[derive(Clone)]
struct HookEndpoint {
    url: String,
    token: String,
}

/// 연결 설정·실행 프로세스·이벤트 전파를 관리한다
pub struct Manager {
    db: Database,
    root: PathBuf,
    running: Mutex<HashMap<String, Running>>,
    pub events: broadcast::Sender<DaemonEvent>,
    shutdown: watch::Receiver<bool>,
    hook_endpoint: std::sync::RwLock<Option<HookEndpoint>>,
    hooks: HookWaiters,
}

impl Manager {
    /// 데몬의 DB·데이터 폴더·종료 신호에 런타임을 연결한다
    pub fn new(db: Database, root: PathBuf, shutdown: watch::Receiver<bool>) -> Self {
        let (events, _) = broadcast::channel(512);
        Self {
            db,
            root,
            running: Mutex::new(HashMap::new()),
            events,
            shutdown,
            hook_endpoint: std::sync::RwLock::new(None),
            hooks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 서버가 바인딩된 뒤 인증된 훅 주소를 설정한다 (토큰은 자식 환경변수로만 전달한다)
    pub fn configure_hook(&self, port: u16, token: String) {
        *self.hook_endpoint.write().expect("훅 주소 잠금") = Some(HookEndpoint {
            url: format!("http://127.0.0.1:{port}/hooks/claude"),
            token,
        });
    }

    /// 데몬 종료 신호 뒤 모든 자식 프로세스와 기록 저장이 끝날 때까지 기다린다
    pub async fn wait_stopped(&self) {
        let mut running = self.running.lock().await;
        for (_, h) in running.drain() {
            let _ = h.task.await;
        }
    }

    /// HTTP PermissionRequest를 공통 승인으로 전환하고 사용자 응답을 기다린다
    pub async fn permission_hook(&self, id: String, payload: Value) -> Result<Value, String> {
        let running = self.running.lock().await;
        if !running
            .get(&id)
            .is_some_and(|h| !h.tx.is_closed() && h.busy.load(Ordering::SeqCst))
        {
            return Err("실행 중인 세션이 없습니다".into());
        }
        let lookup = id.clone();
        let agent = access(&self.db, move |c| repository::get(c, &lookup)).await?;
        if agent.config.kind != AgentKind::Claude
            || !agent.config.settings.claude_hook
            || payload["hook_event_name"] != "PermissionRequest"
        {
            return Err("등록된 PermissionRequest 훅이 아닙니다".into());
        }
        let source = agent.clone();
        let (session, external) =
            access(&self.db, move |c| repository::session(c, &source)).await?;
        if external.as_deref() != payload["session_id"].as_str() {
            return Err("훅의 세션 id가 일치하지 않습니다".into());
        }
        let ctx = Context {
            db: self.db.clone(),
            events: self.events.clone(),
            agent,
            session,
            hooks: self.hooks.clone(),
            hook_endpoint: None,
        };
        let request_id = format!(
            "hook-{}",
            crate::server::new_token().map_err(|e| e.to_string())?
        );
        let (tx, rx) = oneshot::channel();
        self.hooks.lock().await.insert(
            request_id.clone(),
            HookPending {
                agent_id: id,
                reply: tx,
            },
        );
        ctx.emit(AgentEventBody::Approval {
            request_id: request_id.clone(),
            tool: payload["tool_name"].as_str().unwrap_or("tool").into(),
            input_json: payload["tool_input"].to_string(),
        })
        .await?;
        drop(running);
        let mut shutdown = self.shutdown.clone();
        let decision = tokio::select! {r=rx=>r.unwrap_or(ApprovalDecision::Deny),_=tokio::time::sleep(Duration::from_secs(120))=>ApprovalDecision::Deny,_=shutdown.changed()=>ApprovalDecision::Deny};
        if self.hooks.lock().await.remove(&request_id).is_some() {
            let _ = ctx
                .emit(AgentEventBody::ApprovalResolved {
                    request_id,
                    allow: false,
                })
                .await;
        }
        let mut response = if decision.allowed() {
            json!({"behavior":"allow","updatedInput":payload["tool_input"]})
        } else {
            json!({"behavior":"deny","message":"사용자가 거부했거나 대기 시간이 지났습니다"})
        };
        if decision == ApprovalDecision::AllowSession {
            response["updatedPermissions"] = protocol::claude_session_permission(
                payload["tool_name"].as_str().unwrap_or("tool"),
            );
        }
        Ok(json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":response}}))
    }

    /// Phase 3 요청을 수행한다. 변경 요청은 실행 맵 잠금으로 직렬화한다.
    pub async fn request(&self, request: Request) -> Result<ResponseBody, String> {
        if *self.shutdown.borrow() {
            return Err("데몬이 종료 중입니다".into());
        }
        match request {
            Request::TerminalHistory { agent_id } => {
                let (entries, status) = access(&self.db, move |conn| {
                    Ok((
                        repository::terminal_history(conn, &agent_id)?,
                        repository::terminal_status(conn, &agent_id)?,
                    ))
                })
                .await?;
                Ok(ResponseBody::Terminal { entries, status })
            }
            Request::SendMessage {
                agent_id,
                prompt,
                images,
            } => {
                let mut running = self.running.lock().await;
                if !images.is_empty() {
                    let id = agent_id.clone();
                    let agent = access(&self.db, move |conn| repository::get(conn, &id)).await?;
                    if agent.config.kind != AgentKind::Claude
                        && !(agent.config.kind == AgentKind::Codex
                            && !agent.config.settings.codex_exec)
                    {
                        return Err("이미지는 Claude 또는 Codex 대화형 연결에서 지원합니다".into());
                    }
                }
                let root = self.root.clone();
                let stored = tokio::task::spawn_blocking(move || attachments::store(&root, images))
                    .await
                    .map_err(|error| error.to_string())??;
                let result = self
                    .prompt(
                        &mut running,
                        agent_id,
                        AgentPrompt {
                            text: prompt,
                            images: stored.clone(),
                        },
                        false,
                        None,
                    )
                    .await;
                if result.is_err() {
                    attachments::remove(&self.root, &stored);
                }
                result
            }
            Request::PendingApprovals => Ok(ResponseBody::Approvals {
                approvals: access(&self.db, approvals::pending).await?,
            }),
            Request::ResolveQueuedApproval {
                approval_id,
                decision,
            } => {
                let item = access(&self.db, move |conn| approvals::get(conn, approval_id))
                    .await
                    .map_err(|_| "이미 처리되었거나 종료된 승인 요청입니다".to_string())?;
                self.resolve_approval(item, decision).await
            }
            Request::DetectAgents => {
                let results = detection::detect().await;
                let records = results.clone();
                access(&self.db, move |c| repository::detections(c, &records)).await?;
                Ok(ResponseBody::Detection { results })
            }
            Request::ListIntegrations => Ok(ResponseBody::Integrations {
                agents: access(&self.db, repository::list).await?,
            }),
            Request::AgentHistory { agent_id } => {
                let (events, usage) =
                    access(&self.db, move |c| repository::history(c, &agent_id)).await?;
                Ok(ResponseBody::History { events, usage })
            }
            Request::ActivityHistory => Ok(ResponseBody::Activity {
                entries: access(&self.db, repository::activity).await?,
            }),
            Request::ListTasks => Ok(ResponseBody::Tasks {
                tasks: access(&self.db, tasks::list).await?,
            }),
            Request::CreateTask { input } => {
                let _guard = self.running.lock().await;
                let id = crate::server::new_token().map_err(|e| e.to_string())?;
                let task = access(&self.db, move |c| tasks::create(c, &id, input)).await?;
                self.tasks_changed();
                Ok(ResponseBody::Task { task })
            }
            Request::UpdateTask {
                task_id,
                expected_revision,
                input,
            } => {
                let _guard = self.running.lock().await;
                let task = access(&self.db, move |c| {
                    tasks::update(c, &task_id, expected_revision, input)
                })
                .await?;
                self.tasks_changed();
                Ok(ResponseBody::Task { task })
            }
            Request::DeleteTask {
                task_id,
                expected_revision,
            } => {
                let _guard = self.running.lock().await;
                access(&self.db, move |c| {
                    tasks::delete(c, &task_id, expected_revision)
                })
                .await?;
                self.tasks_changed();
                Ok(ResponseBody::Ok)
            }
            Request::StartTask {
                task_id,
                expected_revision,
            } => {
                let mut running = self.running.lock().await;
                let lookup = task_id.clone();
                let task = access(&self.db, move |c| tasks::get(c, &lookup)).await?;
                let agent = task
                    .input
                    .assigned_agent_id
                    .ok_or("작업을 실행할 담당 에이전트를 먼저 선택하세요")?;
                let prompt = if task.input.description.trim().is_empty() {
                    task.input.title
                } else {
                    format!("{}\n\n{}", task.input.title, task.input.description)
                };
                self.prompt(
                    &mut running,
                    agent,
                    prompt.into(),
                    false,
                    Some((task_id, expected_revision)),
                )
                .await
            }
            Request::AddAgent { mut config } => {
                validate(&mut config)?;
                match config.kind {
                    AgentKind::Claude | AgentKind::Codex => {
                        let detected = detection::detect_cli(config.kind).await;
                        if !detected.logged_in {
                            return Err(detected.detail);
                        }
                    }
                    AgentKind::Ollama
                        if !detection::ollama_models()
                            .await?
                            .contains(&config.settings.model) =>
                    {
                        return Err("설치된 Ollama 모델을 선택하세요. OLLAMA_MODELS를 먼저 D 드라이브로 설정하세요".into());
                    }
                    _ => {}
                }
                let id = crate::server::new_token().map_err(|e| e.to_string())?;
                let agent =
                    access(&self.db, move |c| repository::save(c, &id, &config, true)).await?;
                self.changed();
                Ok(ResponseBody::Agent { agent })
            }
            Request::UpdateAgent {
                agent_id,
                mut config,
            } => {
                validate(&mut config)?;
                let mut running = self.running.lock().await;
                let lookup = agent_id.clone();
                if access(&self.db, move |c| repository::paused_prompt(c, &lookup))
                    .await?
                    .is_some()
                {
                    return Err("일시정지한 작업을 재개하거나 중지한 뒤 설정을 변경하세요".into());
                }
                retire(&mut running, &agent_id).await?;
                let agent = access(&self.db, move |c| {
                    repository::save(c, &agent_id, &config, false)
                })
                .await?;
                self.changed();
                Ok(ResponseBody::Agent { agent })
            }
            Request::DeleteAgent { agent_id } => {
                let mut running = self.running.lock().await;
                retire(&mut running, &agent_id).await?;
                let (icon, images) = access(&self.db, move |c| {
                    let tx = c.unchecked_transaction()?;
                    repository::get(&tx, &agent_id)?;
                    let icon = tx.query_row(
                        "SELECT icon_path FROM agents WHERE id=?1",
                        [&agent_id],
                        |r| r.get::<_, Option<String>>(0),
                    )?;
                    tasks::unassign(&tx, &agent_id)?;
                    let images = repository::image_refs(&tx, &agent_id)?;
                    tx.execute("DELETE FROM agents WHERE id=?1", [agent_id])?;
                    tx.commit()?;
                    Ok((icon, images))
                })
                .await?;
                if let Some(path) = icon {
                    let _ = tokio::fs::remove_file(path).await;
                }
                attachments::remove(&self.root, &images);
                self.changed();
                Ok(ResponseBody::Ok)
            }
            Request::SendPrompt { agent_id, prompt } => {
                let mut running = self.running.lock().await;
                self.prompt(&mut running, agent_id, prompt.into(), false, None)
                    .await
            }
            Request::PauseAgent { agent_id } => self.halt(agent_id, true).await,
            Request::StopAgent { agent_id } => self.halt(agent_id, false).await,
            Request::ResumeAgent { agent_id } => {
                let mut running = self.running.lock().await;
                let lookup = agent_id.clone();
                let (agent, prompt, images) = access(&self.db, move |c| {
                    Ok((
                        repository::get(c, &lookup)?,
                        repository::paused_prompt(c, &lookup)?,
                        repository::last_images(c, &lookup)?,
                    ))
                })
                .await?;
                let original = prompt.ok_or("일시정지한 작업이 없습니다")?;
                let prefix = "일시정지한 이전 작업을 이어서 진행하세요. 기존 대화와 파일 상태를 먼저 확인하고 이미 끝낸 작업은 반복하지 마세요.\n\n이전 지시:\n";
                let prompt =
                    if agent.config.kind == AgentKind::Custom || original.starts_with(prefix) {
                        original
                    } else {
                        format!("{prefix}{original}")
                    };
                self.prompt(
                    &mut running,
                    agent_id,
                    AgentPrompt {
                        text: prompt,
                        images,
                    },
                    true,
                    None,
                )
                .await
            }
            Request::ResolveApproval {
                agent_id,
                request_id,
                allow,
            } => {
                let item = access(&self.db, move |conn| {
                    approvals::pending(conn)?
                        .into_iter()
                        .find(|item| item.agent_id == agent_id && item.request_id == request_id)
                        .ok_or(rusqlite::Error::QueryReturnedNoRows)
                })
                .await
                .map_err(|_| "이미 처리되었거나 없는 승인 요청입니다".to_string())?;
                self.resolve_approval(
                    item,
                    if allow {
                        ApprovalDecision::Allow
                    } else {
                        ApprovalDecision::Deny
                    },
                )
                .await
            }
            Request::SetAgentIcon {
                agent_id,
                data_base64,
            } => {
                let _guard = self.running.lock().await;
                let lookup = agent_id.clone();
                access(&self.db, move |c| repository::get(c, &lookup)).await?;
                let path = if let Some(data) = data_base64 {
                    if data.len() > 2 * 1024 * 1024 * 4 / 3 + 4 {
                        return Err("아이콘은 2 MiB 이하여야 합니다".into());
                    }
                    let bytes = STANDARD.decode(data).map_err(|_| "아이콘 인코딩 오류")?;
                    repository::icon_format(&bytes)
                        .ok_or("2 MiB 이하 PNG·JPEG·WebP만 지원합니다")?;
                    let dir = self.root.join("icons");
                    tokio::fs::create_dir_all(&dir)
                        .await
                        .map_err(|e| e.to_string())?;
                    let path = dir.join(format!(
                        "{}.image",
                        crate::server::new_token().map_err(|e| e.to_string())?
                    ));
                    tokio::fs::write(&path, bytes)
                        .await
                        .map_err(|e| e.to_string())?;
                    Some(path.display().to_string())
                } else {
                    None
                };
                let new_path = path.clone();
                let result = access(&self.db, move |c| {
                    let old: Option<String> = c.query_row(
                        "SELECT icon_path FROM agents WHERE id=?1",
                        [&agent_id],
                        |r| r.get(0),
                    )?;
                    c.execute(
                        "UPDATE agents SET icon_path=?2,updated_at=?3 WHERE id=?1",
                        rusqlite::params![agent_id, new_path, crate::now_ms()],
                    )?;
                    Ok((repository::get(c, &agent_id)?, old))
                })
                .await;
                match result {
                    Ok((agent, old)) => {
                        if let Some(old) = old {
                            let _ = tokio::fs::remove_file(old).await;
                        }
                        self.changed();
                        Ok(ResponseBody::Agent { agent })
                    }
                    Err(e) => {
                        if let Some(path) = path {
                            let _ = tokio::fs::remove_file(path).await;
                        }
                        Err(e)
                    }
                }
            }
            _ => Err("지원하지 않는 에이전트 요청".into()),
        }
    }

    /// 등록 목록 변경을 모든 연결에 알린다
    fn changed(&self) {
        let _ = self.events.send(DaemonEvent::AgentsChanged);
    }

    /// 실행 맵→훅 잠금 순서를 유지하고 알림 id·세션을 다시 확인한 뒤 응답한다.
    async fn resolve_approval(
        &self,
        item: PendingApproval,
        decision: ApprovalDecision,
    ) -> Result<ResponseBody, String> {
        let running = self.running.lock().await;
        let h = running
            .get(&item.agent_id)
            .filter(|h| !h.tx.is_closed() && h.busy.load(Ordering::SeqCst))
            .ok_or("실행 중인 승인 요청이 없습니다")?;
        let notification_id = item.id;
        let current = access(&self.db, move |conn| approvals::get(conn, notification_id))
            .await
            .map_err(|_| "이미 처리되었거나 종료된 승인 요청입니다".to_string())?;
        if current != item {
            return Err("승인 요청이 변경되었습니다. 목록을 새로고침하세요".into());
        }
        if decision == ApprovalDecision::AllowSession && current.session_scope.is_none() {
            return Err("이 요청은 항상 허용을 지원하지 않습니다".into());
        }
        let mut hooks = self.hooks.lock().await;
        if let Some(pending) = hooks.get(&item.request_id) {
            if pending.agent_id != item.agent_id || pending.reply.is_closed() {
                return Err("종료되었거나 다른 에이전트의 요청입니다".into());
            }
            let agent_id = item.agent_id.clone();
            let agent = access(&self.db, move |conn| repository::get(conn, &agent_id)).await?;
            access(&self.db, move |conn| {
                approvals::remember_decision(conn, notification_id, decision)
            })
            .await?;
            let ctx = Context {
                db: self.db.clone(),
                events: self.events.clone(),
                agent,
                session: item.session_id,
                hooks: self.hooks.clone(),
                hook_endpoint: None,
            };
            ctx.emit(AgentEventBody::ApprovalResolved {
                request_id: item.request_id.clone(),
                allow: decision.allowed(),
            })
            .await?;
            let pending = hooks.remove(&item.request_id).unwrap();
            pending
                .reply
                .send(decision)
                .map_err(|_| "승인 대기 시간이 지났습니다")?;
            return Ok(ResponseBody::Ok);
        }
        drop(hooks);
        let (tx, rx) = oneshot::channel();
        h.tx.send(Control::Approval {
            id: item.request_id,
            decision,
            notification_id,
            reply: tx,
        })
        .await
        .map_err(|_| "프로세스가 종료되었습니다")?;
        rx.await
            .map_err(|_| "승인 응답 전 프로세스가 종료되었습니다")??;
        Ok(ResponseBody::Ok)
    }

    /// 작업 보드의 명시적 변경을 모든 화면에 알린다.
    fn tasks_changed(&self) {
        let _ = self.events.send(DaemonEvent::TasksChanged);
    }

    /// 지시를 전달하지 못한 실행 예약을 해제하고 화면을 갱신한다.
    async fn release_task(&self, id: Option<String>) -> Result<(), String> {
        if let Some(id) = id {
            access(&self.db, move |c| tasks::release(c, &id)).await?;
            self.tasks_changed();
        }
        Ok(())
    }

    /// 중복 실행을 막고 마지막 세션을 재개하거나 새 프로세스를 시작한다
    async fn prompt(
        &self,
        running: &mut HashMap<String, Running>,
        id: String,
        prompt: AgentPrompt,
        resumed: bool,
        task_start: Option<(String, u32)>,
    ) -> Result<ResponseBody, String> {
        if prompt.text.trim().is_empty()
            || prompt.text.len() > 128 * 1024 + if resumed { 512 } else { 0 }
        {
            return Err("지시는 비어 있지 않은 128 KiB 이하 텍스트여야 합니다".into());
        }
        if running.get(&id).is_some_and(|h| h.tx.is_closed()) {
            let h = running.remove(&id).unwrap();
            let _ = h.task.await;
        }
        let lookup = id.clone();
        let agent = access(&self.db, move |c| repository::get(c, &lookup)).await?;
        let mut config = agent.config.clone();
        validate(&mut config)?;
        let source = agent.clone();
        let (session, external) =
            access(&self.db, move |c| repository::session(c, &source)).await?;
        let active = running.get(&id).filter(|h| !h.tx.is_closed());
        if active.is_some_and(|h| h.busy.load(Ordering::SeqCst)) {
            return Err("현재 턴이 끝나거나 중지된 뒤 지시를 보내세요".into());
        }
        let ctx = Context {
            db: self.db.clone(),
            events: self.events.clone(),
            agent,
            session: session.clone(),
            hooks: self.hooks.clone(),
            hook_endpoint: self
                .hook_endpoint
                .read()
                .map_err(|_| "훅 주소 잠금 실패")?
                .clone(),
        };
        let reservation = task_start.as_ref().map(|(id, _)| id.clone());
        if let Some((task_id, revision)) = task_start {
            let agent_id = id.clone();
            let session_id = session.clone();
            access(&self.db, move |c| {
                tasks::begin(c, &task_id, revision, &agent_id, &session_id)
            })
            .await?;
            self.tasks_changed();
        } else if !resumed {
            let agent_id = id.clone();
            access(&self.db, move |c| tasks::replace_paused(c, &agent_id)).await?;
            self.tasks_changed();
        }
        if let Some(h) = active {
            h.busy.store(true, Ordering::SeqCst);
            if h.tx.send(Control::Prompt(prompt)).await.is_err() {
                h.busy.store(false, Ordering::SeqCst);
                self.release_task(reservation).await?;
                return Err("프로세스가 종료되었습니다. 다시 지시하세요".into());
            }
        } else {
            if let Err(error) = ctx
                .emit(AgentEventBody::State {
                    status: "starting".into(),
                })
                .await
            {
                self.release_task(reservation).await?;
                return Err(error);
            }
            let (tx, rx) = mpsc::channel(16);
            let busy = Arc::new(AtomicBool::new(true));
            let worker_busy = busy.clone();
            let root = self.root.clone();
            let shutdown = self.shutdown.clone();
            let task = tokio::spawn(async move {
                let busy = worker_busy;
                let result = if ctx.agent.config.kind == AgentKind::Ollama {
                    ollama(&ctx, &prompt.text, rx, shutdown).await
                } else {
                    process(&ctx, &root, external, &prompt, rx, busy.clone(), shutdown).await
                };
                ctx.clear_hooks().await;
                if let Err(message) = result {
                    let _ = ctx.emit(AgentEventBody::Error { message }).await;
                    let _ = ctx
                        .emit(AgentEventBody::State {
                            status: "failed".into(),
                        })
                        .await;
                }
                busy.store(false, Ordering::SeqCst);
            });
            running.insert(id, Running { tx, busy, task });
        }
        Ok(ResponseBody::Session {
            session_id: session,
        })
    }

    /// 실행 종료와 기록 저장을 확인한 뒤 일시정지·중지 응답을 돌려준다.
    async fn halt(&self, id: String, pause: bool) -> Result<ResponseBody, String> {
        let mut running = self.running.lock().await;
        if let Some(h) = running.get(&id)
            && !h.tx.is_closed()
            && h.busy.load(Ordering::SeqCst)
        {
            let (tx, rx) = oneshot::channel();
            h.tx.send(Control::Halt { pause, reply: tx })
                .await
                .map_err(|_| "프로세스가 종료되었습니다")?;
            rx.await
                .map_err(|_| "실행 종료 전에 프로세스가 종료되었습니다")??;
            if let Some(h) = running.remove(&id) {
                let _ = h.task.await;
            }
            return Ok(ResponseBody::Ok);
        }
        let lookup = id.clone();
        let (agent, paused) = access(&self.db, move |c| {
            Ok((
                repository::get(c, &lookup)?,
                repository::paused_prompt(c, &lookup)?.is_some(),
            ))
        })
        .await?;
        if !pause && paused {
            retire(&mut running, &id).await?;
            let (session, _) = access(&self.db, move |c| repository::session(c, &agent)).await?;
            let event = AgentEvent {
                agent_id: id,
                session_id: session,
                at_ms: crate::now_ms(),
                body: AgentEventBody::State {
                    status: "stopped".into(),
                },
            };
            let stored = event.clone();
            let record_id = access(&self.db, move |c| repository::record(c, &stored)).await?;
            let _ = self
                .events
                .send(DaemonEvent::AgentEvent { event, record_id });
            return Ok(ResponseBody::Ok);
        }
        Err(if pause {
            "일시정지할 실행 중인 턴이 없습니다"
        } else {
            "중지할 실행 중인 턴이 없습니다"
        }
        .into())
    }
}

#[cfg(test)]
mod tests;

/// 실행이 없을 때만 프로세스를 정리하고 설정 변경을 허용한다
async fn retire(running: &mut HashMap<String, Running>, id: &str) -> Result<(), String> {
    if let Some(h) = running.get(id) {
        if !h.tx.is_closed() && h.busy.load(Ordering::SeqCst) {
            return Err("먼저 실행 중인 턴을 중지하세요".into());
        }
        if !h.tx.is_closed() {
            let (tx, rx) = oneshot::channel();
            let _ = h.tx.send(Control::Shutdown(tx)).await;
            let _ = rx.await;
        }
    }
    if let Some(h) = running.remove(id) {
        let _ = h.task.await;
    }
    Ok(())
}

/// 사용자 입력을 검증하고 작업 폴더를 절대 경로로 정규화한다
fn validate(config: &mut AgentConfig) -> Result<(), String> {
    if config.name.trim().is_empty() || config.name.len() > 200 {
        return Err("이름은 1~200바이트로 입력하세요".into());
    }
    if config.kind == AgentKind::Gemini {
        return Err("Gemini 연동은 보류 중입니다".into());
    }
    let cwd = Path::new(&config.settings.cwd);
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err("존재하는 작업 폴더의 절대 경로를 입력하세요".into());
    }
    if config.settings.permission == PermissionMode::ReadOnly
        && config.settings.sandbox == Sandbox::WorkspaceWrite
        && config.kind == AgentKind::Codex
    {
        return Err("읽기 전용 권한에는 read-only 샌드박스를 선택하세요".into());
    }
    if config
        .settings
        .tools
        .iter()
        .any(|s| s.is_empty() || s.contains([',', '\n', '\r']))
    {
        return Err("도구 이름 형식이 올바르지 않습니다".into());
    }
    if config.kind == AgentKind::Custom {
        let exe = config
            .command
            .first()
            .ok_or("실행 파일과 인자 배열을 입력하세요")?;
        if exe.is_empty()
            || exe.contains("{prompt}")
            || !config
                .command
                .iter()
                .skip(1)
                .any(|s| s.contains("{prompt}"))
        {
            return Err("실행 파일 뒤의 인자에 {prompt} 자리가 필요합니다".into());
        }
        if Path::new(exe)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
        {
            return Err("사용자 정의 명령은 .cmd/.bat 대신 실행 파일을 지정하세요".into());
        }
    }
    Ok(())
}

/// 한 세션의 DB 기록과 화면 전파를 묶는다
struct Context {
    db: Database,
    events: broadcast::Sender<DaemonEvent>,
    agent: Agent,
    session: String,
    hooks: HookWaiters,
    hook_endpoint: Option<HookEndpoint>,
}
impl Context {
    /// 세션 중단·종료 시 훅 HTTP 대기를 거부 응답으로 풀어준다
    async fn clear_hooks(&self) {
        self.hooks
            .lock()
            .await
            .retain(|_, h| h.agent_id != self.agent.id);
    }
    /// 이벤트를 먼저 저장한 뒤 화면에 전파한다. 저장 실패는 실행을 실패시킨다.
    async fn emit(&self, body: AgentEventBody) -> Result<(), String> {
        let event = AgentEvent {
            agent_id: self.agent.id.clone(),
            session_id: self.session.clone(),
            at_ms: crate::now_ms(),
            body,
        };
        let stored = event.clone();
        let record_id = access(&self.db, move |c| repository::record(c, &stored)).await?;
        let _ = self
            .events
            .send(DaemonEvent::AgentEvent { event, record_id });
        Ok(())
    }
    /// 실행 상태와 사용자 지시를 기록한다
    async fn begin(&self, prompt: &AgentPrompt) -> Result<(), String> {
        self.emit(AgentEventBody::State {
            status: "running".into(),
        })
        .await?;
        self.emit(AgentEventBody::Message {
            role: "user".into(),
            text: prompt.text.clone(),
        })
        .await?;
        if !prompt.images.is_empty() {
            self.emit(AgentEventBody::Attachments {
                images: prompt.images.clone(),
            })
            .await?;
        }
        Ok(())
    }
}

/// JSONL 한 줄을 stdin에 완전히 쓰고 flush한다
async fn write_json(stdin: &mut ChildStdin, values: Vec<Value>) -> Result<(), String> {
    for value in values {
        let mut bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        stdin.write_all(&bytes).await.map_err(|e| e.to_string())?;
    }
    stdin.flush().await.map_err(|e| e.to_string())
}

/// 역할을 세션 지시에 포함한다 (프로세스 셸 명령으로 조합하지 않는다)
fn role_prompt(settings: &AgentSettings, prompt: &str) -> String {
    if settings.role.is_empty() {
        prompt.into()
    } else {
        format!("{}\n\n{}", settings.role, prompt)
    }
}

/// Claude·Codex·사용자 정의 명령의 실행 인자를 구성한다
async fn launch(
    ctx: &Context,
    root: &Path,
    external: Option<String>,
    prompt: &str,
) -> Result<(tokio::process::Command, Option<Box<dyn AgentAdapter>>, bool), String> {
    let config = &ctx.agent.config;
    let s = &config.settings;
    let (path, args, adapter, oneshot): (
        PathBuf,
        Vec<String>,
        Option<Box<dyn AgentAdapter>>,
        bool,
    ) = match config.kind {
        AgentKind::Claude => {
            let dir = root.join("runtime");
            tokio::fs::create_dir_all(&dir)
                .await
                .map_err(|e| e.to_string())?;
            let mcp = dir.join(format!("{}-mcp.json", ctx.agent.id));
            tokio::fs::write(&mcp, b"{\"mcpServers\":{}}")
                .await
                .map_err(|e| e.to_string())?;
            let mut tools = s.tools.clone();
            if s.permission == PermissionMode::ReadOnly {
                tools.retain(|t| matches!(t.as_str(), "Read" | "Glob" | "Grep"));
            }
            let mut args = [
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--setting-sources",
                "project",
                "--strict-mcp-config",
                "--mcp-config",
            ]
            .map(String::from)
            .to_vec();
            args.extend([
                mcp.display().to_string(),
                "--tools".into(),
                tools.join(","),
                "--permission-mode".into(),
                "manual".into(),
            ]);
            if s.claude_hook {
                let endpoint = ctx
                    .hook_endpoint
                    .as_ref()
                    .ok_or("훅 서버 주소가 없습니다")?;
                let settings = json!({"hooks":{"PermissionRequest":[{"matcher":"*","hooks":[{"type":"http","url":format!("{}/{}",endpoint.url,ctx.agent.id),"headers":{"Authorization":"Bearer $MONOCHROME_HOOK_TOKEN"},"allowedEnvVars":["MONOCHROME_HOOK_TOKEN"],"timeout":125,"onFailure":"block"}]}]}});
                let hook_file = dir.join(format!("{}-hooks.json", ctx.agent.id));
                tokio::fs::write(&hook_file, settings.to_string())
                    .await
                    .map_err(|e| e.to_string())?;
                args.extend(["--settings".into(), hook_file.display().to_string()]);
            } else {
                args.extend(["--permission-prompt-tool".into(), "stdio".into()]);
            }
            if let Some(id) = external {
                args.extend(["--resume".into(), id]);
            }
            if !s.model.is_empty() {
                args.extend(["--model".into(), s.model.clone()]);
            }
            (
                detection::find_cli("claude").ok_or("Claude CLI가 없습니다")?,
                args,
                Some(Box::new(Claude::new())),
                false,
            )
        }
        AgentKind::Codex if !s.codex_exec => (
            detection::find_cli("codex").ok_or("Codex CLI가 없습니다")?,
            vec!["app-server".into()],
            Some(Box::new(Codex::new(s.clone(), external))),
            false,
        ),
        AgentKind::Codex => {
            let mut args = vec!["exec".into()];
            if let Some(id) = external {
                args.extend(["resume".into(), id]);
            } else {
                args.extend([
                    "--sandbox".into(),
                    serde_json::to_value(s.sandbox)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .into(),
                ]);
            }
            args.extend(["--json".into(), "--skip-git-repo-check".into()]);
            // exec resume에는 --sandbox가 없으므로 설정 인자로 현재 격리 수준을 다시 적용한다.
            args.extend([
                "-c".into(),
                format!(
                    "sandbox_mode={}",
                    serde_json::to_value(s.sandbox).unwrap().as_str().unwrap()
                ),
            ]);
            if !s.model.is_empty() {
                args.extend(["--model".into(), s.model.clone()]);
            }
            args.push("-".into());
            (
                detection::find_cli("codex").ok_or("Codex CLI가 없습니다")?,
                args,
                Some(Box::new(CodexExec)),
                true,
            )
        }
        AgentKind::Custom => {
            let args = config
                .command
                .iter()
                .skip(1)
                .map(|a| a.replace("{prompt}", &role_prompt(s, prompt)))
                .collect();
            (PathBuf::from(&config.command[0]), args, None, true)
        }
        _ => return Err("프로세스 실행을 지원하지 않는 종류".into()),
    };
    let mut cmd = detection::command(&path, &args)?;
    cmd.current_dir(&s.cwd)
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1");
    if config.kind == AgentKind::Claude && s.claude_hook {
        cmd.env(
            "MONOCHROME_HOOK_TOKEN",
            &ctx.hook_endpoint
                .as_ref()
                .ok_or("훅 접속 정보가 없습니다")?
                .token,
        );
    }
    Ok((cmd, adapter, oneshot))
}

/// 프로세스를 관리하며 stdout·명령·주기적 한도 조회·종료 신호를 함께 처리한다
async fn process(
    ctx: &Context,
    root: &Path,
    external: Option<String>,
    prompt: &AgentPrompt,
    mut rx: mpsc::Receiver<Control>,
    busy: Arc<AtomicBool>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), String> {
    let (mut cmd, mut adapter, oneshot) = launch(ctx, root, external, &prompt.text).await?;
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let _process_group = process_group::ProcessGroup::attach(&child)
        .map_err(|e| format!("프로세스 그룹 설정 실패: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("stdin 파이프 누락")?;
    let mut stdout = BufReader::new(child.stdout.take().ok_or("stdout 파이프 누락")?).split(b'\n');
    // stderr를 계속 비워 파이프 교착을 막는다. 인증 정보가 있을 수 있어 원문을 로그에 쓰지 않는다.
    let stderr = child.stderr.take().ok_or("stderr 파이프 누락")?;
    let stderr_task = tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut sink = tokio::io::sink();
        let _ = tokio::io::copy(&mut reader, &mut sink).await;
    });
    ctx.begin(prompt).await?;
    if let Some(a) = adapter.as_mut() {
        write_json(&mut stdin, a.initialize()).await?;
        write_json(
            &mut stdin,
            a.message_images(
                &role_prompt(&ctx.agent.config.settings, &prompt.text),
                &attachments::load(root, &prompt.images)?,
            )?,
        )
        .await?;
    }
    let mut stdin = Some(stdin);
    if oneshot {
        if ctx.agent.config.kind == AgentKind::Codex {
            stdin
                .as_mut()
                .unwrap()
                .write_all(role_prompt(&ctx.agent.config.settings, &prompt.text).as_bytes())
                .await
                .map_err(|e| e.to_string())?;
        }
        drop(stdin.take());
    }
    let mut tick = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(60),
        Duration::from_secs(60),
    );
    let mut shutdown_reply = None;
    let mut halt_reply = None;
    let mut halt_deadline = tokio::time::Instant::now();
    let mut completed = false;
    let result:Result<(),String>=async{
        'running: loop{tokio::select!{
            line=stdout.next_segment()=>{
                let Some(bytes)=line.map_err(|e|e.to_string())? else{
                    let status=child.wait().await.map_err(|e|e.to_string())?;
                    if halt_reply.is_some(){break;}
                    if !status.success(){return Err(format!("CLI가 종료 코드 {status}로 끝났습니다"));}
                    if adapter.is_none(){ctx.emit(AgentEventBody::TurnCompleted{failed:false,usage_json:"null".into()}).await?;}
                    else if !completed && busy.load(Ordering::SeqCst){return Err("턴 완료 이벤트 없이 CLI가 종료되었습니다".into());}
                    break;
                };
                if bytes.is_empty(){continue;}
                if bytes.len()>8*1024*1024{return Err("CLI 출력 한 줄이 8 MiB를 넘었습니다".into());}
                if let Some(a)=adapter.as_mut(){
                    let value:Value=serde_json::from_slice(&bytes).map_err(|e|format!("CLI JSON 형식이 바뀌었습니다: {e}"))?;
                    let (events,send)=a.receive(&value)?;
                    if let Some(input)=stdin.as_mut(){write_json(input,send).await?;}
                    for event in events {
                        let done=matches!(event,AgentEventBody::TurnCompleted{..});
                        if halt_reply.is_some() {
                            if done { break 'running; }
                            if matches!(event,AgentEventBody::Approval{..}|AgentEventBody::ApprovalResolved{..}|AgentEventBody::State{..}) { continue; }
                        }
                        ctx.emit(event).await?;
                        if done{completed=true;if !oneshot{busy.store(false,Ordering::SeqCst);}}
                    }
                }else{
                    ctx.emit(AgentEventBody::Message{role:"assistant".into(),text:String::from_utf8_lossy(&bytes).into_owned()}).await?;
                }
            }
            control=rx.recv()=>match control {
                Some(Control::Prompt(prompt))=>{
                    completed=false;ctx.begin(&prompt).await?;
                    let a=adapter.as_mut().ok_or("입력 어댑터가 없습니다")?;
                    write_json(stdin.as_mut().ok_or("stdin이 닫혔습니다")?,a.message_images(&role_prompt(&ctx.agent.config.settings,&prompt.text), &attachments::load(root,&prompt.images)?)?).await?;
                }
                Some(Control::Approval{id,decision,notification_id,reply})=>{
                    let answer=async{
                        access(&ctx.db, move |conn| approvals::get(conn,notification_id)).await?;
                        let value=adapter.as_mut().ok_or("승인 기능이 없습니다")?.approval_scoped(&id,decision)?;
                        write_json(stdin.as_mut().ok_or("stdin이 닫혔습니다")?,vec![value]).await?;
                        access(&ctx.db,move |conn| approvals::remember_decision(conn,notification_id,decision)).await?;
                        ctx.emit(AgentEventBody::ApprovalResolved{request_id:id,allow:decision.allowed()}).await
                    }.await;
                    let _=reply.send(answer);
                }
                Some(Control::Halt{pause,reply})=>{
                    if completed || !busy.load(Ordering::SeqCst){let _=reply.send(Err("현재 턴이 이미 종료되었습니다".into()));continue;}
                    halt_reply=Some((pause,reply));
                    halt_deadline=tokio::time::Instant::now()+Duration::from_secs(2);
                    let interrupt=adapter.as_mut().and_then(|a|a.interrupt());
                    if let (Some(value),Some(input))=(interrupt,stdin.as_mut()){write_json(input,vec![value]).await?;}
                    else{break;}
                }
                Some(Control::Shutdown(reply))=>{shutdown_reply=Some(reply);break;}
                None=>break,
            },
            _=tick.tick()=>{
                if let (Some(a),Some(input))=(adapter.as_mut(),stdin.as_mut())
                    && let Some(value)=a.usage(){write_json(input,vec![value]).await?;
                }
            }
            _=tokio::time::sleep_until(halt_deadline),if halt_reply.is_some()=>{break;}
            _=shutdown.changed()=>{ctx.emit(AgentEventBody::State{status:"stopped".into()}).await?;break;}
        }}
        Ok(())
    }.await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    // Job 핸들을 닫아 CLI가 띄운 하위 프로세스까지 정리한 후 상태를 알린다.
    drop(_process_group);
    stderr_task.abort();
    let _ = stderr_task.await;
    ctx.clear_hooks().await;
    if let Some((pause, reply)) = halt_reply {
        let halted = async {
            result?;
            ctx.emit(if pause {
                AgentEventBody::Paused
            } else {
                AgentEventBody::State {
                    status: "stopped".into(),
                }
            })
            .await
        }
        .await;
        let _ = reply.send(halted.clone());
        return halted;
    }
    if let Some(reply) = shutdown_reply {
        let _ = reply.send(());
    }
    result
}

/// Ollama의 대화 결과를 기록한다. API 요청을 중단하면 모델 생성도 연결 종료로 취소된다.
async fn ollama(
    ctx: &Context,
    prompt: &str,
    mut rx: mpsc::Receiver<Control>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), String> {
    ctx.begin(&prompt.to_string().into()).await?;
    let id = ctx.agent.id.clone();
    let (events, _) = access(&ctx.db, move |c| repository::history(c, &id)).await?;
    let mut messages = vec![];
    if !ctx.agent.config.settings.role.is_empty() {
        messages.push(json!({"role":"system","content":ctx.agent.config.settings.role}));
    }
    for e in events {
        if let AgentEventBody::Message { role, text } = e.body {
            messages.push(json!({"role":role,"content":text}));
        }
    }
    let request = async {
        let response=reqwest::Client::builder().no_proxy().build().map_err(|e|e.to_string())?.post("http://127.0.0.1:11434/api/chat")
            .json(&json!({"model":ctx.agent.config.settings.model,"messages":messages,"stream":false}))
            .timeout(Duration::from_secs(240)).send().await.map_err(|e|e.to_string())?.error_for_status().map_err(|e|e.to_string())?;
        let value: Value = response.json().await.map_err(|e| e.to_string())?;
        let text = value["message"]["content"]
            .as_str()
            .ok_or("Ollama 응답 형식이 바뀌었습니다")?;
        ctx.emit(AgentEventBody::Message {
            role: "assistant".into(),
            text: text.into(),
        })
        .await?;
        ctx.emit(AgentEventBody::TurnCompleted{failed:false,usage_json:json!({"prompt_eval_count":value["prompt_eval_count"],"eval_count":value["eval_count"]}).to_string()}).await
    };
    tokio::select! {
        result=request=>result,
        _=shutdown.changed()=>ctx.emit(AgentEventBody::State{status:"stopped".into()}).await,
        control=rx.recv()=>{
            ctx.clear_hooks().await;
            match control {
                Some(Control::Halt{pause,reply})=>{
                    let result=ctx.emit(if pause {AgentEventBody::Paused} else {AgentEventBody::State{status:"stopped".into()}}).await;
                    let _=reply.send(result.clone());result
                }
                Some(Control::Shutdown(reply))=>{let result=ctx.emit(AgentEventBody::State{status:"stopped".into()}).await;let _=reply.send(());result}
                _=>ctx.emit(AgentEventBody::State{status:"stopped".into()}).await,
            }
        }
    }
}
