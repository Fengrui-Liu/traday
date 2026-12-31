//! Public, user-connected JSON tables. The model only ever sees a tool and a
//! schema. It cannot change the destination, headers, or path of a request.
use super::*;
use crate::model::Designer;
use crate::net::{pinned_client, validate_url as validate_net_url, UrlPolicy};
use crate::tools::SHARED;
use crate::warehouse::{dataset::Plan, Stamp};
use reqwest::Url;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
#[ts(rename = "TableInput")]
pub struct Endpoint {
    #[schemars(length(min = 1, max = 48))]
    pub name: String,
    #[schemars(length(min = 1, max = 2048))]
    pub url: String,
    #[schemars(length(max = 160))]
    pub path: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Feed {
    pub id: String,
    pub(super) name: String,
    pub(super) url: String,
    pub(super) path: String,
    pub(super) fields: Value,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Select {
    #[serde(default = "default_limit")]
    #[schemars(range(min = 1, max = 250))]
    limit: usize,
    #[serde(default)]
    offset: usize,
}
fn default_limit() -> usize {
    50
}

impl Endpoint {
    pub fn validate(&self) -> Result<Url> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            return Err("请填写 1 至 48 字的来源名称".into());
        }
        let path = self.path.trim();
        if path.len() > 160 || (!path.is_empty() && !path.starts_with('/')) {
            return Err("数据路径须为 JSON Pointer，根数组请留空".into());
        }
        validate_url(&self.url)
    }
    pub fn proposal(args: Value, question: &str) -> Result<Value> {
        let input: Self = crate::tools::parse_validated(args)?;
        input.validate()?;
        if !question.match_indices(input.url.as_str()).any(|(i, _)| {
            let rest = &question[i + input.url.len()..];
            rest.is_empty()
                || rest
                    .starts_with(|c: char| c.is_whitespace() || "。，、；！）】」’”>\"".contains(c))
        }) {
            return Err("只能申请接入用户本轮提供的完整地址".into());
        }
        Ok(json!({"op":"connect","input":input}))
    }
}
impl Feed {
    pub async fn connect(
        sources: &Sources,
        epoch: u64,
        input: Endpoint,
        designer: Option<Designer>,
    ) -> Result<Self> {
        let url = input.validate()?;
        let (batch, stamp) = fetch(
            sources,
            epoch,
            url.clone(),
            input.path.trim(),
            &Stamp::default(),
        )
        .await?;
        let (rows, fields) = batch.ok_or("没有接入数据")?;
        let inferred = Plan::infer(&rows);
        let plan = if let Some(designer) = designer {
            sources.access(epoch)?;
            let profile = inferred.profile(&rows);
            designer.design(sources, epoch, profile).await?
        } else {
            inferred
        };
        let feed = Self {
            id: format!("json_{}", uuid::Uuid::new_v4().simple()),
            name: input.name.trim().to_string(),
            url: url.to_string(),
            path: input.path.trim().to_string(),
            fields,
        };
        sources.access(epoch)?;
        feed.import(sources, plan, rows, stamp, true).await?;
        Ok(feed)
    }
    async fn import(
        &self,
        sources: &Sources,
        plan: Plan,
        rows: Vec<Value>,
        stamp: Stamp,
        create: bool,
    ) -> Result<()> {
        let w = sources.warehouse.clone();
        let id = self.id.clone();
        tokio::task::spawn_blocking(move || {
            if create {
                w.import(&id, &plan, &rows, &stamp)
            } else {
                w.refresh(&id, &plan, &rows, &stamp)
            }
        })
        .await
        .map_err(|_| "本地接入中断")?
    }
    pub fn source(&self) -> ConnectionSource {
        ConnectionSource {
            id:self.id.clone(),name:self.name.clone(),kind:"https_json",external:true,
            summary:"公开 JSON 表 · 本地数据仓库，每 5 分钟按需检查更新",
            probe:json!({"name":self.id,"arguments":{"limit":1}}),
            tools:vec![SourceTool::new(
                &self.id,
                "读取用户授权的公开 JSON 表，快照按接口原顺序，历史表按时间倒序返回，从 offset (默认 0) 起取 limit (默认 50，最多 250) 条。asOf 是读取时刻，业务日期以数据字段为准。",
                SHARED,json!({"asOf":"读取时间","rows":[self.fields]}),
                |ctx,p:Select|Box::pin(async move {
                    if !(1..=250).contains(&p.limit){return Err("limit 应为 1 至 250".into())}
                    let id=&ctx.connection.ok_or("未指定连接")?.id;
                    let plan=ctx.sources.sync_table(id,ctx.epoch).await?;
                    ctx.sources.warehouse.page(id,&plan,p.limit,p.offset)
                })
            )]
        }
    }
    pub async fn sync(&self, s: &Sources, epoch: u64) -> Result<Plan> {
        let w = &s.warehouse;
        let _guard = w.lock(&self.id).await;
        s.access(epoch)?;
        let old = w.stamp(&self.id)?;
        let plan = w.plan(&self.id)?;
        if let Some(plan) = &plan {
            if old.fresh() {
                return Ok(plan.clone());
            }
        }
        let (batch, stamp) = fetch(s, epoch, validate_url(&self.url)?, &self.path, &old).await?;
        s.access(epoch)?;
        if let Some((rows, fields)) = batch {
            if self
                .fields
                .as_object()
                .unwrap()
                .keys()
                .ne(fields.as_object().unwrap().keys())
            {
                return Err("公开表的列已变化，已保留本地数据，请核对新结构".into());
            }
            let create = plan.is_none();
            let plan = plan.unwrap_or_else(|| Plan::infer(&rows));
            self.import(s, plan.clone(), rows, stamp, create).await?;
            Ok(plan)
        } else {
            w.renew(&self.id, stamp.next_check)?;
            plan.ok_or("未找到本地表结构".into())
        }
    }
}
fn validate_url(raw: &str) -> Result<Url> {
    validate_net_url(raw, UrlPolicy::PUBLIC_HTTPS_STRICT).map(|(url, _)| url)
}
async fn fetch(
    sources: &Sources,
    epoch: u64,
    url: Url,
    path: &str,
    old: &Stamp,
) -> Result<(Option<(Vec<Value>, Value)>, Stamp)> {
    let host = url.domain().ok_or("缺少来源域名")?;
    let client = pinned_client(&url, true, Duration::from_secs(15), "traday").await?;
    let req = client.get(url.clone()).header("Accept", "application/json");
    let (body, stamp) = sources
        .download(epoch, host, req, old, 300, 2_000_000)
        .await?;
    let Some(mut root) = body else {
        return Ok((None, stamp));
    };
    let rows = root
        .pointer_mut(path)
        .and_then(Value::as_array_mut)
        .ok_or("该路径下没有行数组")?;
    let fields = schema(rows)?;
    Ok((Some((std::mem::take(rows), fields)), stamp))
}
fn schema(rows: &[Value]) -> Result<Value> {
    if rows.is_empty() || rows.len() > 10000 {
        return Err("需要 1 至 10000 行数据".into());
    }
    let mut fields = serde_json::Map::new();
    for row in rows {
        let obj = row.as_object().ok_or("每行须为一条记录")?;
        if obj.is_empty() || obj.len() > 32 || (!fields.is_empty() && obj.keys().ne(fields.keys()))
        {
            return Err("每行必须有相同的列，最多 32 列".into());
        }
        for (key, value) in obj {
            if key.is_empty()
                || key.len() > 80
                || key.chars().any(char::is_control)
                || matches!(key.as_str(), "__proto__" | "prototype" | "constructor")
            {
                return Err("列名无效".into());
            }
            let kind = match value {
                Value::String(s) if s.len() <= 4096 => "string",
                Value::Null => "null",
                Value::Number(_) => "number",
                Value::Bool(_) => "boolean",
                _ => return Err("只支持短文本、数字、布尔值和空值".into()),
            };
            let entry = fields.entry(key.clone()).or_insert(json!(kind));
            if *entry == "null" {
                *entry = json!(kind)
            } else if kind != "null" && *entry != kind {
                *entry = json!("mixed")
            }
        }
    }
    Ok(Value::Object(fields))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bound_source_addresses_and_tables() {
        for url in [
            "http://example.org/a",
            "https://user:pass@example.org",
            "https://localhost/",
            "https://127.0.0.1",
            "https://example.org:8080/db",
            "https://api.example.org/data?token=a",
            "https://[::1]",
        ] {
            assert!(validate_url(url).is_err());
        }
        for ip in [
            "127.0.0.1",
            "10.1.0.1",
            "100.64.0.1",
            "169.254.169.254",
            "192.168.1.1",
            "198.18.0.1",
            "255.255.255.255",
        ] {
            assert!(!crate::net::is_public_ip(ip.parse().unwrap()))
        }
        assert!(schema(&[]).is_err());
        assert!(schema(&[json!({"__proto__":1})]).is_err());
        assert!(schema(&[json!({"a":1}), json!({"b":2})]).is_err());
        assert_eq!(
            schema(&[json!({"a":null}), json!({"a":2})]).unwrap(),
            json!({"a":"number"})
        );
    }
}
