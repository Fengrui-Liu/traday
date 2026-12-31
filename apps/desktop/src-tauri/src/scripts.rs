//! Local implementation of OpenUI's create-script and named Query contract.
//! QuickJS lives in a disposable child. The parent alone owns the registry,
//! data authorization, deadlines and cache. Neither code nor data go on argv.
use crate::{
    model::Result,
    sources::Sources,
    tools::{parse_validated, Caller, InterpreterRequest, ToolSpec},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{OnceCell, Semaphore},
    time::timeout,
};

pub const CREATE: &str = "openui_create_script";
pub const CHILD: &str = "--traday-quickjs";
const MAX_CALLS: usize = 8;
const MAX_OUTPUT: usize = 256 * 1024;
const MAX_CODE: usize = 32 * 1024;
const TIMEOUT: &str = "本地计算超时，请缩小数据范围或优化脚本";
const MAX_SCRIPTS: usize = 16;

#[derive(Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Script {
    #[schemars(regex(pattern = "^calc_[a-zA-Z0-9_]{1,56}$"))]
    pub name: String,
    #[schemars(length(min = 1, max = 32768))]
    pub code: String,
    #[schemars(length(min = 1, max = 8))]
    pub tools: BTreeSet<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    #[schemars(regex(pattern = "^calc_[a-zA-Z0-9_]{1,56}$"))]
    name: String,
    #[schemars(length(min = 1, max = 32768))]
    code: String,
    args: BTreeMap<String, Value>,
}

pub fn definition() -> ToolSpec {
    ToolSpec::agent::<Create>(
        CREATE,
        "创建或更新一个命名的本地计算脚本并用真实数据试跑。name 用 calc_ 开头。code 为同步 JavaScript 函数体（不包函数），用 args 读取筛选参数，以 tool('工具名', {connection:连接id, ...}) 读取已授权的共享数据工具。至少一次，最多8次。禁止网络、文件、异步和模拟数据。return {rows:[对象,...], 其他字段...}。args 为本次试跑的真实参数。成功后在 OpenUI 使用 Query('脚本名', {同名参数:筛选值}, {rows:[]})，字符串使用双引号。脚本随用户确认的组件保存，错误可修改后重试。",
    )
}

impl Script {
    fn check(&self) -> Result<()> {
        let suffix = self.name.strip_prefix("calc_").unwrap_or("");
        if suffix.is_empty()
            || suffix.len() > 56
            || !suffix
                .bytes()
                .all(|b| b == b'_' || b.is_ascii_alphanumeric())
            || self.code.trim().is_empty()
            || self.code.len() > MAX_CODE
            || self.tools.len() > MAX_CALLS
        {
            return Err("计算脚本名称或长度无效".into());
        }
        Ok(())
    }
}

pub fn validate_list(scripts: &[Script]) -> Result<()> {
    let mut names = BTreeSet::new();
    for s in scripts {
        s.check()?;
        if s.tools.is_empty() || !names.insert(&s.name) || names.len() > MAX_SCRIPTS {
            return Err("计算脚本重复、过多或未绑定数据".into());
        }
    }
    Ok(())
}

type Cell = Arc<OnceCell<(Instant, Value)>>;
#[derive(Default)]
pub struct Cache {
    results: Mutex<HashMap<String, Cell>>,
    pending: Mutex<HashMap<uuid::Uuid, tokio::sync::oneshot::Sender<()>>>,
}
impl Cache {
    pub fn clear(&self) {
        self.results.lock().unwrap().clear();
        self.pending.lock().unwrap().clear();
    }
    pub fn cancel(&self, id: uuid::Uuid) {
        self.pending.lock().unwrap().remove(&id);
    }
    pub fn register(&self, id: uuid::Uuid) -> Result<tokio::sync::oneshot::Receiver<()>> {
        let mut pending = self.pending.lock().unwrap();
        if pending.contains_key(&id) || pending.len() >= 64 {
            return Err("计算请求重复或过多".into());
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        pending.insert(id, tx);
        Ok(rx)
    }
    fn cell(&self, key: String) -> Result<Cell> {
        let mut map = self.results.lock().unwrap();
        map.retain(|_, c| match c.get() {
            Some((time, _)) => time.elapsed() < Duration::from_secs(300),
            None => Arc::strong_count(c) > 1,
        });
        if let Some(hit) = map.get(&key) {
            return Ok(hit.clone());
        }
        if map.len() >= 64 {
            let oldest = map
                .iter()
                .filter_map(|(k, c)| c.get().map(|(t, _)| (*t, k.clone())))
                .min();
            if let Some((_, key)) = oldest {
                map.remove(&key);
            } else {
                return Err("计算任务过多，请稍后重试".into());
            }
        }
        let cell = Cell::default();
        map.insert(key, cell.clone());
        Ok(cell)
    }
}

pub async fn create(
    sources: &Sources,
    input: Value,
    date: &str,
    epoch: u64,
) -> Result<(Script, Value)> {
    let Create { name, code, args } = parse_validated(input)?;
    let mut script = Script {
        name,
        code,
        tools: BTreeSet::new(),
    };
    let (data, used) = execute(sources, &script, json!(args), date, epoch).await?;
    script.tools = used;
    // A preview with the trial's exact code, inputs and authority can reuse it.
    if let Ok(entry) = sources
        .scripts
        .cell(json!([epoch, date, script, args]).to_string())
    {
        let _ = entry.set((Instant::now(), data.clone()));
    }
    Ok((script, data))
}

pub async fn query(
    sources: &Sources,
    script: Script,
    request: InterpreterRequest,
    date: &str,
    epoch: u64,
) -> Result<Value> {
    sources.access(epoch)?;
    if script.name != request.name || script.tools.is_empty() {
        return Err("未绑定此计算脚本".into());
    }
    script.check()?;
    let cell = sources
        .scripts
        .cell(json!([epoch, date, script, request.arguments]).to_string())?;
    let (_, value) = cell
        .get_or_try_init(|| async {
            let (result, _) = execute(sources, &script, request.arguments, date, epoch).await?;
            Ok::<_, String>((Instant::now(), result))
        })
        .await?;
    sources.access(epoch)?;
    Ok(value.clone())
}

async fn execute(
    sources: &Sources,
    script: &Script,
    args: Value,
    date: &str,
    epoch: u64,
) -> Result<(Value, BTreeSet<String>)> {
    script.check()?;
    if !args.is_object() || args.to_string().len() > 16384 {
        return Err("计算参数无效或过长".into());
    }
    static SLOTS: Semaphore = Semaphore::const_new(6);
    timeout(Duration::from_secs(30), async {
        let _permit = SLOTS.acquire().await.map_err(|_| "计算队列已关闭")?;
        let descriptors = sources.descriptors(Caller::Dashboard, epoch)?;
        let allowed: BTreeMap<_, _> = descriptors
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| {
                d["callers"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|v| v == "agent"))
            })
            .map(|d| (d["name"].as_str().unwrap().to_owned(), d))
            .collect();
        if allowed.is_empty() || script.tools.iter().any(|t| !allowed.contains_key(t)) {
            return Err("计算依赖的数据来源已停用或未授权".into());
        }
        let mut command = Command::new(std::env::current_exe().map_err(|_| "无法定位计算引擎")?);
        command
            .env_clear()
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(not(test))]
        command.arg(CHILD);
        #[cfg(test)]
        command
            .args(["--exact", "scripts::tests::worker_process", "--nocapture"])
            .env("TRADAY_TEST_WORKER", "1");
        let mut child = command.spawn().map_err(|_| "无法启动本地计算引擎")?;
        let mut stdin = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut send = json!({"code":script.code,"args":args});
        let mut used = BTreeSet::new();
        let mut as_of = BTreeSet::new();
        let mut sec_cache = BTreeMap::new();
        let mut providers = BTreeSet::new();
        let mut truncated = false;
        let mut budget = Duration::from_millis(1500);
        let mut bytes = 0;
        for turn in 0..=MAX_CALLS {
            let start = Instant::now();
            let message = timeout(budget, async {
                let failure = "计算引擎已中断，请检查内存或脚本";
                stdin
                    .write_all(format!("{send}\n").as_bytes())
                    .await
                    .map_err(|_| failure)?;
                loop {
                    let line = lines
                        .next_line()
                        .await
                        .map_err(|_| failure)?
                        .ok_or(failure)?;
                    // libtest writes a preamble when we use the test binary as a worker.
                    if line.is_empty() {
                        continue;
                    }
                    #[cfg(test)]
                    if !line.starts_with('{') {
                        continue;
                    }
                    return serde_json::from_str::<Value>(&line).map_err(|_| "计算结果格式无效");
                }
            })
            .await
            .map_err(|_| TIMEOUT)??;
            budget = budget.saturating_sub(start.elapsed());
            sources.access(epoch)?;
            if let Some(e) = message["error"].as_str() {
                return Err(format!("计算失败 · {e}"));
            }
            if let Some(result) = message.get("result") {
                if used.is_empty() {
                    return Err("计算脚本必须读取真实数据工具".into());
                }
                let rows = result["rows"]
                    .as_array()
                    .ok_or("计算脚本必须返回含 rows 的对象")?;
                if rows.len() > 4096 || !rows.iter().all(Value::is_object) {
                    return Err("rows 必须是最多 4096 行的对象数组".into());
                }
                let mut result = result.clone();
                // Keep cache provenance from the host even if a script drops or overrides it.
                result
                    .as_object_mut()
                    .ok_or("计算结果格式无效")?
                    .remove("secCache");
                if let Some((_, cache)) = sec_cache.into_iter().next() {
                    result["secCache"] = cache;
                }
                result["columns"] = crate::tools::columns(&result["rows"]);
                result["truncated"] = json!(truncated || result["truncated"] == true);
                result["provider"] = json!(providers.into_iter().collect::<Vec<_>>().join(" · "));
                result["source"] = json!(script.name);
                result["connection"] = json!(format!("local/{}", script.name));
                if result.get("asOf").is_none() && as_of.len() == 1 {
                    result["asOf"] = json!(as_of.first());
                }
                if result.to_string().len() > MAX_OUTPUT {
                    return Err("计算结果过大，请聚合或缩小范围".into());
                }
                return Ok((result, used));
            }
            let request: InterpreterRequest =
                serde_json::from_value(message).map_err(|_| "计算工具调用无效")?;
            let tool = allowed
                .get(&request.name)
                .ok_or("计算仅能读取已授权的共享数据工具")?;
            if !script.tools.is_empty() && !script.tools.contains(&request.name) {
                return Err("脚本调用了试跑时未验证的工具".into());
            }
            if turn == MAX_CALLS {
                return Err("单次计算最多调用 8 次工具".into());
            }
            let mut args = request.arguments;
            if args.is_object() && args.get("connection").is_none() {
                args["connection"] = tool["connection"].clone()
            }
            send = sources
                .run(Caller::Dashboard, &request.name, args, date, epoch)
                .await?;
            bytes += send.to_string().len();
            if bytes > 2 * 1024 * 1024 {
                return Err("计算输入过大，请缩小范围".into());
            }
            used.insert(request.name);
            if let Some(p) = send["provider"].as_str() {
                providers.insert(p.to_string());
            }
            if let Some(time) = send["secCache"]["observedAt"].as_str() {
                sec_cache.insert(time.to_owned(), send["secCache"].clone());
            }
            if let Some(d) = send["asOf"].as_str() {
                as_of.insert(d.to_string());
            }
            truncated |= send["truncated"] == true;
        }
        Err("计算调用过多".into())
    })
    .await
    .map_err(|_| TIMEOUT)?
}

// No JS module loader or OS bindings. Only this synchronous, JSON-only RPC
// crosses the VM boundary. Waiting for host tools does not consume JS time.
pub fn worker() {
    use rquickjs::{CatchResultExt, Context, Function, Runtime};
    use std::io::{stdin, stdout, Write};
    fn receive() -> String {
        let mut line = String::new();
        if stdin().read_line(&mut line).unwrap_or(0) == 0 {
            std::process::exit(1)
        }
        line
    }
    fn send(value: Value) {
        println!("{value}");
        let _ = stdout().flush();
    }
    let request: Value = match serde_json::from_str(&receive()) {
        Ok(r) => r,
        Err(_) => return,
    };
    let Ok(rt) = Runtime::new() else { return };
    rt.set_memory_limit(32 * 1024 * 1024);
    rt.set_max_stack_size(512 * 1024);
    let Ok(context) = Context::full(&rt) else {
        return;
    };
    context.with(|ctx| {
        let run = || -> rquickjs::Result<String> {
            let invoke = Function::new(ctx.clone(), |name: String, input: String| {
                if name.len() > 128 || input.len() > 16384 {
                    std::process::exit(1)
                }
                let Ok(arguments) = serde_json::from_str::<Value>(&input) else {
                    std::process::exit(1)
                };
                send(json!({"name":name,"arguments":arguments}));
                receive()
            })?;
            let exec: Function = ctx.eval(
                r#"(function(code, params, invoke) {
              "use strict";
              const {parse,stringify}=JSON;
              const tool=(name,args={})=>parse(invoke(name,stringify(args)));
              const result=Function("args","tool",'"use strict";\n'+code)(parse(params),tool);
              if(!result || typeof result!=="object" || typeof result.then==="function")
                throw Error("return {rows: [...]} is required (synchronous JS)");
              return stringify(result);
            })"#,
            )?;
            exec.call((
                request["code"].as_str().unwrap_or(""),
                request["args"].to_string(),
                invoke,
            ))
        };
        match run().catch(&ctx) {
            Ok(raw) if raw.len() <= MAX_OUTPUT => match serde_json::from_str::<Value>(&raw) {
                Ok(result) => send(json!({"result":result})),
                Err(_) => send(json!({"error":"请返回 JSON 对象"})),
            },
            Ok(_) => send(json!({"error":"计算结果过大，请聚合数据"})),
            Err(e) => send(json!({"error":e.to_string().chars().take(300).collect::<String>()})),
        }
    });
}
#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn cancel_one_query_or_revoke_authority() {
        let cache = super::Cache::default();
        let id = uuid::Uuid::new_v4();
        let first = cache.register(id).unwrap();
        assert!(cache.register(id).is_err());
        let mut second = cache.register(uuid::Uuid::new_v4()).unwrap();
        cache.cancel(id);
        assert!(first.await.is_err());
        assert_eq!(
            second.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        );
        cache.clear();
        assert!(second.await.is_err());
    }

    #[test]
    fn worker_process() {
        if std::env::var_os("TRADAY_TEST_WORKER").is_some() {
            super::worker()
        }
    }
}
