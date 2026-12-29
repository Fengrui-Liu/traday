//! Only the local link is stored in traday. Codex owns the transcript and titles.
use super::*;
use crate::{store::Store, tools::Caller};
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;
use tokio::io::Lines;
use tokio::process::{Child, ChildStdout};
use uuid::Uuid;

const STORAGE: &str = "无法读写本机对话关联";
const UNAVAILABLE: &str = "此对话不在当前 Codex 账号的可用列表中，请检查账号或归档状态";
const BUSY: &str = "Codex 正占用这条对话。请等回复完成，切换到其他对话后重试。";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scope {
    epoch: u64,
    date: String,
    use_methods: bool,
}
impl Scope {
    pub fn new(epoch: u64, date: String, use_methods: bool) -> Self {
        Self {
            epoch,
            date,
            use_methods,
        }
    }
    pub fn key(&self, sources: &Sources) -> Result<String> {
        // epoch is process-local. Compare the actual access set across restarts.
        let online = sources.access(self.epoch)?;
        let catalog = sources.connections(Caller::Agent, self.epoch)?;
        let mut ids: Vec<_> = catalog
            .as_array()
            .ok_or(STORAGE)?
            .iter()
            .map(|v| v["id"].as_str().unwrap_or_default())
            .collect();
        ids.sort_unstable();
        Ok(json!([online, ids, self.date, self.use_methods]).to_string())
    }
}

// Unified persistent chat link storage shared by CLI providers (Codex, Antigravity).
pub fn create_for(db: &Store, provider: &str, key: &str) -> Result<Uuid> {
    let id = Uuid::new_v4();
    db.0.lock()
        .map_err(|_| STORAGE)?
        .execute(
            "INSERT INTO provider_chats(chat_id, provider, scope) VALUES(?1,?2,?3)",
            params![id.to_string(), provider, key],
        )
        .map_err(|_| STORAGE)?;
    Ok(id)
}

pub fn lookup_remote(db: &Store, provider: &str, scope: &str, id: &str) -> Result<Option<String>> {
    db.0.lock()
        .map_err(|_| STORAGE)?
        .query_row(
            "SELECT remote_id FROM provider_chats WHERE chat_id=?1 AND provider=?2 AND scope=?3",
            params![id, provider, scope],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(|_| STORAGE)?
        .ok_or_else(|| "对话权限已变化，请重新打开对话".into())
}

pub fn bind_remote(
    db: &Store,
    provider: &str,
    scope: &str,
    id: &str,
    remote_id: &str,
    title: Option<&str>,
) -> Result<()> {
    let written = db
        .0
        .lock()
        .map_err(|_| STORAGE)?
        .execute(
            "UPDATE provider_chats SET remote_id=?1, title=COALESCE(NULLIF(title,''), ?2) WHERE chat_id=?3 AND provider=?4 AND scope=?5 AND remote_id IS NULL",
            params![remote_id, title, id, provider, scope],
        )
        .map_err(|_| STORAGE)?;
    if written != 1 {
        return Err("对话关联已变化，已停止发送".into());
    }
    Ok(())
}

pub fn links_for(
    db: &Store,
    provider: &str,
    key: &str,
    id: Option<Uuid>,
) -> Result<HashMap<String, (String, String)>> {
    let conn = db.0.lock().map_err(|_| STORAGE)?;
    let mut statement = conn
        .prepare("SELECT remote_id, chat_id, COALESCE(title,'') FROM provider_chats WHERE provider=?1 AND scope=?2 AND remote_id IS NOT NULL AND (?3 IS NULL OR chat_id=?3)")
        .map_err(|_| STORAGE)?;
    let rows = statement
        .query_map(params![provider, key, id.map(|v| v.to_string())], |r| {
            Ok((r.get(0)?, (r.get(1)?, r.get(2)?)))
        })
        .map_err(|_| STORAGE)?;
    rows.collect::<rusqlite::Result<_>>()
        .map_err(|_| STORAGE.into())
}

pub fn forget_for(db: &Store, provider: &str, key: &str, id: Uuid) -> Result<()> {
    // Removing a local shortcut must not destroy a conversation in another app.
    db.0.lock()
        .map_err(|_| STORAGE)?
        .execute(
            "DELETE FROM provider_chats WHERE chat_id=?1 AND provider=?2 AND scope=?3",
            params![id.to_string(), provider, key],
        )
        .map_err(|_| STORAGE)?;
    Ok(())
}

pub fn rename_for(db: &Store, provider: &str, key: &str, id: Uuid, title: &str) -> Result<()> {
    let trimmed = title.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 120 {
        return Err("请使用 1 到 120 个字符的对话标题".into());
    }
    let updated =
        db.0.lock()
            .map_err(|_| STORAGE)?
            .execute(
                "UPDATE provider_chats SET title=?1 WHERE chat_id=?2 AND provider=?3 AND scope=?4",
                params![trimmed, id.to_string(), provider, key],
            )
            .map_err(|_| STORAGE)?;
    if updated != 1 {
        return Err(UNAVAILABLE.into());
    }
    Ok(())
}

pub struct Chat {
    db: Store,
    scope: String,
    id: String,
    pub thread: Option<String>,
    pub cwd: PathBuf,
}
impl Chat {
    pub fn open(
        db: &Store,
        root: &Path,
        sources: &Sources,
        req: &Request,
        id: Uuid,
    ) -> Result<Self> {
        let scope = Scope {
            epoch: req.epoch,
            date: req.date.clone(),
            use_methods: req.research.enabled(),
        }
        .key(sources)?;
        let id = id.to_string();
        let thread = lookup_remote(db, "codex", &scope, &id)?;
        let cwd = root.join("Codex").join(&id);
        for dir in [cwd.parent().unwrap(), &cwd] {
            if dir.is_symlink() {
                return Err("Codex 对话目录无效".into());
            }
            if !dir.is_dir() {
                std::fs::create_dir(dir).map_err(|_| "无法创建 Codex 对话目录")?;
            }
        }
        Ok(Self {
            db: db.clone(),
            scope,
            id,
            thread,
            cwd,
        })
    }

    pub fn bind(&self, thread: &str) -> Result<()> {
        Uuid::parse_str(thread).map_err(|_| "Codex 会话标识无效")?;
        bind_remote(&self.db, "codex", &self.scope, &self.id, thread, None)
    }
}

pub fn create(db: &Store, key: &str) -> Result<Uuid> {
    create_for(db, "codex", key)
}

fn links(db: &Store, key: &str, id: Option<Uuid>) -> Result<HashMap<String, String>> {
    Ok(links_for(db, "codex", key, id)?
        .into_iter()
        .map(|(remote, (chat, _))| (remote, chat))
        .collect())
}

pub fn forget(db: &Store, key: &str, id: Uuid) -> Result<()> {
    forget_for(db, "codex", key, id)
}

pub struct Rpc {
    child: Child,
    _dir: tempfile::TempDir,
    pub stdin: ChildStdin,
    pub lines: Lines<BufReader<ChildStdout>>,
    serial: u64,
}

impl Rpc {
    pub async fn open() -> Result<Self> {
        let exe = executable().ok_or("未检测到 Codex，请先安装并登录")?;
        let dir = tempfile::tempdir().map_err(|_| "无法创建独立会话目录")?;
        let mut child = codex_command(&exe, dir.path())
            .spawn()
            .map_err(|_| "无法启动本机 Codex")?;
        let stdin = child.stdin.take().ok_or("无法写入 Codex")?;
        let lines = BufReader::new(child.stdout.take().ok_or("无法读取 Codex")?).lines();
        let mut rpc = Self {
            child,
            _dir: dir,
            stdin,
            lines,
            serial: 0,
        };
        rpc.request("initialize",json!({"capabilities":{"experimentalApi":true},"clientInfo":{"name":"traday","version":"0.1.0"}})).await?;
        write(&mut rpc.stdin, json!({"method":"initialized","params":{}})).await?;
        Ok(rpc)
    }
    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.serial += 1;
        let id = self.serial;
        let exchange = async {
            write(
                &mut self.stdin,
                json!({"method":method,"id":id,"params":params}),
            )
            .await?;
            while let Some(line) = self.lines.next_line().await.map_err(|_| "Codex 读取失败")? {
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if v.get("method").is_some() {
                    if v.get("id").is_some() {
                        write(&mut self.stdin, unavailable_request(&v)).await?;
                    }
                    continue;
                }
                if v["id"] != id {
                    continue;
                }
                if !v["error"].is_null() {
                    if v["error"]["message"]
                        .as_str()
                        .is_some_and(|m| m.contains("active writer"))
                    {
                        return Err(BUSY.into());
                    }
                    return Err(format!(
                        "Codex {method} 失败，错误码 {}",
                        v["error"]["code"]
                    ));
                }
                return Ok(v["result"].clone());
            }
            Err("Codex 意外退出，请检查版本和登录状态".into())
        };
        tokio::time::timeout(Duration::from_secs(60), exchange)
            .await
            .map_err(|_| "Codex 会话请求超时")?
    }

    pub async fn finish(mut self) {
        // stdin EOF lets Codex flush the rollout and relinquish the writer before the other client resumes.
        drop(self.stdin);
        let _ = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
    }

    async fn visible(&mut self, ids: &[&str]) -> Result<Vec<Value>> {
        let mut found = vec![];
        for chunk in ids.chunks(100) {
            let mut cursor = Value::Null;
            loop {
                let page = self
                    .request(
                        "thread/list",
                        json!({
                            "includedThreadIds":chunk,"currentAccountOnly":true,"modelProviders":[],
                            "limit":100,"sortKey":"updated_at","cursor":cursor
                        }),
                    )
                    .await?;
                for t in page["data"].as_array().ok_or(UNAVAILABLE)? {
                    if t["id"].as_str().is_some_and(|s| chunk.contains(&s)) {
                        found.push(t.clone())
                    }
                }
                if page["nextCursor"].is_null() {
                    break;
                }
                if cursor == page["nextCursor"] {
                    return Err("Codex 对话分页异常".into());
                }
                cursor = page["nextCursor"].clone();
            }
        }
        Ok(found)
    }
    pub async fn check(&mut self, id: &str) -> Result<()> {
        let found = self.visible(&[id]).await?;
        let item = found.first().ok_or(UNAVAILABLE)?;
        if item["status"]["type"] == "active" {
            return Err(BUSY.into());
        }
        Ok(())
    }
    async fn history(&mut self, id: &str) -> Result<Value> {
        let mut messages = Vec::new();
        let mut cursor = Value::Null;
        loop {
            let page=self.request("thread/turns/list",json!({"threadId":id,"itemsView":"full","sortDirection":"asc","limit":32,"cursor":cursor})).await?;
            for turn in page["data"].as_array().ok_or(UNAVAILABLE)? {
                append_messages(turn, &mut messages);
            }
            if page["nextCursor"].is_null() {
                break;
            }
            if cursor == page["nextCursor"] {
                return Err("Codex 历史分页异常".into());
            }
            cursor = page["nextCursor"].clone();
        }
        Ok(json!(messages))
    }
}

// Never promote tool outputs, unconfirmed actions, or markup from the other client into executable cards.
fn append_messages(turn: &Value, dest: &mut Vec<Value>) {
    for item in turn["items"].as_array().into_iter().flatten() {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        let (role, text) = match item["type"].as_str() {
            Some("userMessage") => (
                "user",
                item["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["type"] == "text")
                    .filter_map(|c| c["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Some("agentMessage")
                if item["phase"] != "commentary" && turn["status"] == "completed" =>
            {
                (
                    "assistant",
                    item["text"].as_str().unwrap_or_default().to_owned(),
                )
            }
            _ => continue,
        };
        if !text.is_empty() {
            dest.push(json!({"role":role,"id":id,"content":text,"turnId":turn["id"],"clientId":item["clientId"]}));
        }
    }
}

pub async fn list(db: &Store, key: &str) -> Result<Value> {
    let map = links(db, key, None)?;
    if map.is_empty() {
        return Ok(json!([]));
    }
    let mut rpc = Rpc::open().await?;
    let ids = map.keys().map(String::as_str).collect::<Vec<_>>();
    let mut result = vec![];
    for t in rpc.visible(&ids).await? {
        let Some(id) = t["id"].as_str().and_then(|s| map.get(s)) else {
            continue;
        };
        let title = t["name"]
            .as_str()
            .or_else(|| t["preview"].as_str())
            .unwrap_or("新对话");
        // Existing threads keep their original name in Codex.
        let title = title
            .strip_prefix("Traday · ")
            .or_else(|| title.strip_prefix("traday · "))
            .unwrap_or(title);
        result.push(
            json!({"id":id,"title":title,"createdAt":1000*t["updatedAt"].as_i64().unwrap_or(0)}),
        );
    }
    result.sort_by_key(|t| std::cmp::Reverse(t["createdAt"].as_i64()));
    Ok(json!(result))
}

pub async fn read(db: &Store, key: &str, id: Uuid, title: Option<String>) -> Result<Value> {
    let map = links(db, key, Some(id))?;
    let thread = map.keys().next().ok_or(UNAVAILABLE)?;
    let mut rpc = Rpc::open().await?;
    rpc.check(thread).await?;
    if let Some(title) = title {
        if title.trim().is_empty() || title.chars().count() > 120 {
            return Err("请使用 1 到 120 个字符的对话标题".into());
        }
        rpc.request(
            "thread/name/set",
            json!({"threadId":thread,"name":format!("Traday · {}",title.trim())}),
        )
        .await?;
        return Ok(Value::Null);
    }
    rpc.history(thread).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;

    fn request(question: &str) -> Request {
        serde_json::from_value(json!({
            "provider":"codex","question":question,"guide":"","current":"",
            "runId":Uuid::new_v4(),"history":"","workspace":{"boards":[]},"date":"","epoch":0
        }))
        .unwrap()
    }
    fn scope(sources: &Sources) -> String {
        Scope {
            epoch: 0,
            date: String::new(),
            use_methods: false,
        }
        .key(sources)
        .unwrap()
    }

    #[test]
    fn persistent_chats_inherit_codex_settings_on_start_and_resume() {
        let root = tempfile::tempdir().unwrap();
        let db = store::open(&root.path().join("traday.sqlite")).unwrap();
        let sources = Sources::new(true);
        let id = create(&db, &scope(&sources)).unwrap();
        let req = request("test");
        let session = CodexSession::for_chat(true);
        let first = Chat::open(&db, root.path(), &sources, &req, id).unwrap();
        let params = session.params("guide", json!([]), Some(&first));
        assert_eq!(
            params,
            json!({"cwd":first.cwd,"developerInstructions":"guide","ephemeral":false,"dynamicTools":[]})
        );
        let thread = Uuid::new_v4().to_string();
        first.bind(&thread).unwrap();
        let again = Chat::open(&db, root.path(), &sources, &req, id).unwrap();
        let params = session.params("guide", json!([]), Some(&again));
        assert_eq!(
            params,
            json!({"cwd":again.cwd,"developerInstructions":"guide","threadId":thread,"excludeTurns":true})
        );
    }

    #[test]
    fn link_is_unique_durable_and_access_scoped() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("traday.sqlite");
        let db = store::open(&path).unwrap();
        let sources = Sources::new(false);
        let key = scope(&sources);
        let a = create(&db, &key).unwrap();
        let b = create(&db, &key).unwrap();
        let req = request("first");
        let first = Chat::open(&db, root.path(), &sources, &req, a).unwrap();
        let t = Uuid::new_v4().to_string();
        let params = CodexSession::for_chat(false).params("test", json!([]), Some(&first));
        assert_eq!(params["ephemeral"], false);
        assert_eq!(params["config"]["web_search"], "disabled");
        first.bind(&t).unwrap();
        assert!(first.bind(&Uuid::new_v4().to_string()).is_err());
        let second = Chat::open(&db, root.path(), &sources, &req, b).unwrap();
        assert!(second.bind(&t).is_err());
        assert_ne!(first.cwd, second.cwd);
        drop((db, first, second));
        let db = store::open(&path).unwrap();
        let again = Chat::open(&db, root.path(), &sources, &req, a).unwrap();
        assert_eq!(again.thread.as_ref(), Some(&t));
        let params = CodexSession::for_chat(false).params("next", json!([]), Some(&again));
        assert_eq!(params["threadId"], t);
        assert!(params.get("dynamicTools").is_none() && params.get("ephemeral").is_none());
        assert_eq!(links(&db, &key, None).unwrap().len(), 1);
        assert!(links(&db, &scope(&Sources::new(true)), None)
            .unwrap()
            .is_empty());
        let mut other = request("no");
        other.date = "2025-01-02".into();
        assert!(Chat::open(&db, root.path(), &sources, &other, a).is_err());
        other.date.clear();
        other.research = serde_json::from_value(json!({"suggest":false,"enabled":true})).unwrap();
        assert!(Chat::open(&db, root.path(), &sources, &other, a).is_err());
        forget(&db, &key, a).unwrap();
        assert!(Chat::open(&db, root.path(), &sources, &req, a).is_err());
    }

    #[test]
    fn history_includes_only_user_text_and_final_answers() {
        let mut messages = vec![];
        append_messages(
            &json!({"id":"turn","status":"completed","items":[
              {"type":"userMessage","id":"u","clientId":"traday-1","content":[{"type":"text","text":"first"},{"type":"localImage","path":"private"}]},
              {"type":"agentMessage","phase":"commentary","id":"c","text":"working"},
              {"type":"dynamicToolCall","id":"tool","text":"execute"},
              {"type":"agentMessage","phase":"final_answer","id":"a","text":"reply"}
            ]}),
            &mut messages,
        );
        append_messages(
            &json!({"status":"interrupted","items":[{"type":"agentMessage","id":"x","text":"partial"}]}),
            &mut messages,
        );
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["content"], "first");
        assert_eq!(messages[0]["clientId"], "traday-1");
        assert_eq!(messages[1]["content"], "reply");
    }

    // Run against a temporary CODEX_HOME with a fixture Responses API, or opt in
    // to the real local account to verify discovery by a second Codex client.
    #[tokio::test]
    #[ignore = "creates one persistent synthetic conversation with the local Codex CLI"]
    async fn shared_codex_chat() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("traday.sqlite");
        let db = store::open(&path).unwrap();
        let sources = Sources::new(false);
        let key = scope(&sources);
        let id = create(&db, &key).unwrap();
        let (_stop, mut stop) = watch::channel(false);
        let req = request("会话接续测试。请记住暗号「青梅七号」，只回复「收到」。不要调用工具。");
        let first = Chat::open(&db, root.path(), &sources, &req, id).unwrap();
        let approvals = super::approvals::ApprovalHub::deny_all(&req.run_id);
        let response = reply(
            &req,
            Some(ChatSession::Codex(&first)),
            &sources,
            &approvals,
            &mut stop,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(response["action"], "answer");
        drop((first, db));
        let db = store::open(&path).unwrap();
        let req2 = request("请只回复对话中最早的暗号和后来的颜色。不要调用工具。");
        let chat = Chat::open(&db, root.path(), &sources, &req2, id).unwrap();
        let tid = chat.thread.as_ref().unwrap();
        eprintln!("test thread {tid}");
        let list = list(&db, &key).await.unwrap();
        assert_eq!(list[0]["id"], id.to_string());
        let saved = read(&db, &key, id, None).await.unwrap();
        assert_eq!(saved[0]["content"], req.question);
        assert_eq!(saved[1]["content"], response["text"]);

        // Independent client, no traday adapter or UI context.
        let mut other = Rpc::open().await.unwrap();
        let opened = other
            .request(
                "thread/resume",
                json!({"threadId":tid,"sandbox":"read-only","approvalPolicy":"never"}),
            )
            .await
            .unwrap();
        assert_eq!(opened["thread"]["id"], *tid);
        let text = "再记住颜色是天蓝。请只回答刚才的暗号。不要调用工具。";
        let turn = other
            .request(
                "turn/start",
                json!({"threadId":tid,"input":[{"type":"text","text":text}]}),
            )
            .await
            .unwrap();
        loop {
            let line = tokio::time::timeout(CODEX_IDLE, other.lines.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let event: Value = serde_json::from_str(&line).unwrap();
            if event["method"] == "turn/completed"
                && event["params"]["turn"]["id"] == turn["turn"]["id"]
            {
                assert_eq!(event["params"]["turn"]["status"], "completed");
                break;
            }
        }
        other.finish().await;
        let saved = read(&db, &key, id, None).await.unwrap();
        assert_eq!(saved[2]["content"], text);
        let approvals2 = super::approvals::ApprovalHub::deny_all(&req2.run_id);
        let last = reply(
            &req2,
            Some(ChatSession::Codex(&chat)),
            &sources,
            &approvals2,
            &mut stop,
            |_| {},
        )
        .await
        .unwrap();
        let history = read(&db, &key, id, None).await.unwrap();
        assert_eq!(history.as_array().unwrap().len(), 6);
        assert_eq!(history[4]["content"], req2.question);
        assert_eq!(history[5]["content"], last["text"]);
        assert_eq!(
            links(&db, &key, Some(id)).unwrap().get(tid),
            Some(&id.to_string())
        );
        if std::env::var_os("TRADAY_TEST_LIVE_CHAT").is_some() {
            assert!(history[3]["content"].as_str().unwrap().contains("青梅七号"));
            let answer = last["text"].as_str().unwrap();
            assert!(answer.contains("青梅七号") && answer.contains("天蓝"));
        }
    }
}
