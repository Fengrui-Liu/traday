use crate::{
    store::Store,
    tools::{parse_validated, ToolSpec},
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Profile,
    Rule,
    Experience,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Debug, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Method {
    id: String,
    revision: i64,
    kind: Kind,
    title: String,
    body: String,
    group: String,
    tags: Vec<String>,
    scope: String,
    quote: String,
    enabled: bool,
    updated_at: String,
}

fn check(text: &str, limit: usize, required: bool) -> Result<()> {
    if (required && text.trim().is_empty()) || text.chars().count() > limit || text.contains('\0') {
        return Err(format!(
            "请检查研究方法内容，必填项不能为空，当前字段最多 {limit} 字"
        ));
    }
    Ok(())
}

fn db(_: rusqlite::Error) -> String {
    "无法读写本机研究方法，请重试".into()
}
fn decode(document: String) -> Result<Method> {
    serde_json::from_str(&document).map_err(|_| "研究方法记录无法读取".into())
}
const CHANGED: &str = "研究方法已经变化，请重新打开后再试";

fn current(conn: &Connection, id: &str) -> Result<Option<Method>> {
    conn.query_row(
        "SELECT document FROM method_versions WHERE id=?1 ORDER BY revision DESC LIMIT 1",
        [id],
        |r| r.get(0),
    )
    .optional()
    .map_err(db)?
    .map(decode)
    .transpose()
}

impl Store {
    pub fn methods(&self, history: Option<&str>) -> Result<Vec<Method>> {
        let conn = self.conn()?;
        let query = if history.is_some() {
            "SELECT document FROM method_versions WHERE id=?1 ORDER BY revision DESC"
        } else {
            "SELECT document FROM method_versions AS v
             WHERE revision=(SELECT max(revision) FROM method_versions WHERE id=v.id)
             ORDER BY rowid DESC"
        };
        let mut stmt = conn.prepare(query).map_err(db)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(history), |r| {
                r.get::<_, String>(0)
            })
            .map_err(db)?;
        rows.map(|row| decode(row.map_err(db)?)).collect()
    }

    pub fn change_method(&self, mut item: Method, remove: bool) -> Result<Option<Method>> {
        Uuid::parse_str(&item.id).map_err(|_| "无效的方法标识")?;
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(db)?;
        let old = current(&tx, &item.id)?;
        if old.as_ref().map_or(0, |m| m.revision) != item.revision
            || old.as_ref().is_some_and(|m| m.kind != item.kind)
        {
            return Err(CHANGED.into());
        }
        if remove {
            if old.is_none() {
                return Err(CHANGED.into());
            }
            tx.execute("DELETE FROM method_versions WHERE id=?1", [&item.id])
                .map_err(db)?;
            tx.commit().map_err(db)?;
            return Ok(None);
        }
        item.title = item.title.trim().to_owned();
        item.body = item.body.trim().to_owned();
        item.group = item.group.trim().to_owned();
        item.scope = item.scope.trim().to_owned();
        if item.kind == Kind::Profile {
            item.title = "投资画像".into();
            let exists = "SELECT EXISTS(SELECT 1 FROM method_versions
                WHERE revision=1 AND json_extract(document, '$.kind')='profile')";
            if old.is_none()
                && tx
                    .query_row(exists, [], |r| r.get::<_, bool>(0))
                    .map_err(db)?
            {
                return Err("已有投资画像，请在原画像上编辑".into());
            }
        }
        check(&item.title, 80, true)?;
        check(&item.body, 6000, true)?;
        check(&item.group, 40, false)?;
        check(&item.scope, 180, false)?;
        check(&item.quote, 800, false)?;
        if item.tags.len() > 12 {
            return Err("最多 12 个标签".into());
        }
        for tag in &item.tags {
            check(tag, 24, true)?;
        }
        item.revision += 1;
        item.updated_at = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO method_versions(id,revision,document) VALUES(?1,?2,?3)",
            params![
                item.id,
                item.revision,
                serde_json::to_string(&item).map_err(|_| "无法保存方法")?
            ],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(Some(item))
    }
}

// A proposal has no authority to write, enable or choose an existing record.
#[derive(Deserialize, Serialize, JsonSchema, Clone, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct Suggestion {
    kind: Kind,
    #[schemars(length(min = 1, max = 80))]
    title: String,
    #[schemars(length(min = 1, max = 6000))]
    body: String,
    #[schemars(length(min = 1, max = 800))]
    quote: String,
    #[schemars(length(max = 180))]
    scope: String,
}
impl Suggestion {
    fn check(&self) -> Result<()> {
        check(&self.title, 80, true)?;
        check(&self.body, 6000, true)?;
        check(&self.quote, 800, true)?;
        check(&self.scope, 180, false)
    }
}
#[derive(Deserialize)]
pub struct Reference {
    id: String,
    revision: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Page {
    #[serde(default)]
    offset: usize,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Research {
    enabled: bool,
    suggest: bool,
    reference: Option<Reference>,
    draft: Option<Suggestion>,
    #[serde(skip)]
    available: Vec<Value>,
    #[serde(skip)]
    selected: Option<Value>,
}

impl Research {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn prepare(&mut self, store: &Store) -> Result<()> {
        if let Some(ref draft) = self.draft {
            draft.check()?;
        }
        if !self.enabled && self.reference.is_none() {
            return Ok(());
        }
        for m in store.methods(None)? {
            // Never send source quotes, unrelated versions or disabled items through a tool.
            let view = json!({"kind":m.kind,"title":m.title,"body":m.body,"scope":m.scope,"group":m.group,"tags":m.tags,"revision":m.revision});
            if self
                .reference
                .as_ref()
                .is_some_and(|r| r.id == m.id && r.revision == m.revision)
            {
                self.selected = Some(view);
            } else if self.enabled && m.enabled {
                self.available.push(view);
            }
        }
        if self.reference.is_some() && self.selected.is_none() {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub fn input(&self) -> Value {
        json!({"reference":self.selected,"previousDraft":self.draft})
    }
    pub fn tools(&self) -> Vec<ToolSpec> {
        self.definitions(false)
    }
    pub fn registration(&self) -> Vec<ToolSpec> {
        self.definitions(true)
    }
    fn definitions(&self, register: bool) -> Vec<ToolSpec> {
        let mut tools = vec![];
        if self.suggest || register {
            tools.push(ToolSpec::agent::<Suggestion>(
                "propose_method",
                "当用户在本轮明确表达自己的投资经验、规则、长期偏好或要求修改上一份方法草稿时，提议可编辑的研究方法。kind 分别为 experience、rule、profile。quote 必须逐字摘录本轮用户原话，限 800 字。title 限 80 字，body 为完整自然语言内容，scope 为适用范围，未知填空字符串。仅供确认，不能保存或启用。",
            ));
        }
        if !self.available.is_empty() || register && self.enabled {
            tools.push(ToolSpec::agent::<Page>(
                "read_research_methods",
                "分析投资问题前读取已启用的研究方法，按范围选择适用的画像、规则与经验。offset 从 0 开始，按 nextOffset 翻页。",
            ));
        }
        tools
    }
    pub fn read(&self, args: Value) -> Result<Value> {
        let Page { offset } = parse_validated(args)?;
        if offset >= self.available.len() {
            return Err("没有可读取的研究方法".into());
        }
        let mut end = offset;
        let mut size = 0;
        for item in &self.available[offset..] {
            size += item.to_string().len();
            if end > offset && size > 48000 {
                break;
            }
            end += 1;
        }
        Ok(
            json!({"methods":&self.available[offset..end],"nextOffset":(end<self.available.len()).then_some(end)}),
        )
    }
    pub fn proposal(&self, args: Value, question: &str) -> Result<Suggestion> {
        if !self.suggest {
            return Err("对话建议已关闭".into());
        }
        let mut draft: Suggestion = parse_validated(args)?;
        draft.check()?;
        if !question.contains(&draft.quote) {
            return Err("请逐字引用本轮用户说过的原话，不能引用助手的回答".into());
        }
        if draft.kind == Kind::Profile {
            draft.title = "投资画像".into();
            draft.scope.clear();
        }
        Ok(draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use std::path::Path;
    fn item(kind: Kind) -> Method {
        Method {
            id: Uuid::new_v4().to_string(),
            revision: 0,
            title: "检查".into(),
            kind,
            body: "核对收入与现金流".into(),
            enabled: false,
            scope: String::new(),
            group: String::new(),
            tags: vec![],
            quote: "未授权发送的原话".into(),
            updated_at: String::new(),
        }
    }
    fn save(s: &Store, m: Method) -> Method {
        s.change_method(m, false).unwrap().unwrap()
    }

    #[test]
    fn independent_history_and_conflicts() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let first = save(&db, item(Kind::Rule));
        let mut next = first.clone();
        next.body = "增加回款核查".into();
        let second = save(&db, next);
        assert!(db.change_method(first.clone(), true).is_err());
        assert!(db.change_method(first.clone(), false).is_err());
        assert_eq!(
            db.methods(Some(&first.id)).unwrap(),
            vec![second.clone(), first]
        );
        assert_eq!(db.methods(None).unwrap(), vec![second.clone()]);
        assert_eq!(db.load().unwrap()["revision"], 0);
        db.change_method(second.clone(), true).unwrap();
        assert!(db.methods(Some(&second.id)).unwrap().is_empty());
    }

    #[test]
    fn only_one_profile_and_no_empty_records() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let mut profile = save(&db, item(Kind::Profile));
        assert!(db.change_method(item(Kind::Profile), false).is_err());
        profile.body = " \t\n ".into();
        assert!(db.change_method(profile, false).is_err());
        let mut change = item(Kind::Rule);
        change.tags = vec!["foo".into(); 13];
        assert!(db.change_method(change, false).is_err());
    }

    #[test]
    fn context_never_sends_source_quotes_and_checks_reference_version() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let disabled = save(&db, item(Kind::Experience));
        let mut m = item(Kind::Rule);
        m.enabled = true;
        m.body = "已启用的规则".into();
        save(&db, m);
        let mut research = Research::default();
        research.prepare(&db).unwrap();
        assert!(research.read(json!({})).is_err());
        assert!(research.tools().is_empty());
        let mut allowed = Research {
            enabled: true,
            ..Default::default()
        };
        allowed.prepare(&db).unwrap();
        let page = allowed.read(json!({})).unwrap();
        assert_eq!(page["methods"].as_array().unwrap().len(), 1);
        assert_eq!(page["methods"][0]["body"], "已启用的规则");
        assert!(page["methods"][0].get("quote").is_none());
        assert!(allowed.read(json!({"caller":"dashboard"})).is_err());
        let mut explicit = Research {
            reference: Some(Reference {
                id: disabled.id.clone(),
                revision: 1,
            }),
            ..Default::default()
        };
        explicit.prepare(&db).unwrap();
        assert_eq!(explicit.input()["reference"]["body"], disabled.body);
        assert!(explicit.input()["reference"].get("quote").is_none());
        save(&db, disabled);
        let mut stale = Research {
            reference: explicit.reference,
            ..Default::default()
        };
        assert!(stale.prepare(&db).is_err());
    }

    #[test]
    fn proposal_requires_exact_words_and_cannot_activate() {
        let args = json!({"kind":"experience","title":"核对库存","scope":"制造业","body":"比较库存与收入","quote":"我要核对库存"});
        let question = "以后我要核对库存。";
        assert!(Research::default()
            .proposal(args.clone(), question)
            .is_err());
        let allowed = Research {
            suggest: true,
            ..Default::default()
        };
        let schema = &allowed.tools()[0].parameters;
        assert!(!schema.to_string().contains("$ref"));
        assert_eq!(
            schema["properties"]["kind"]["enum"],
            json!(["profile", "rule", "experience"])
        );
        assert!(allowed.proposal(args.clone(), question).is_ok());
        assert!(allowed.proposal(args.clone(), "没有这句原话").is_err());
        let mut forged = args;
        forged["enabled"] = json!(true);
        assert!(allowed.proposal(forged, question).is_err());
    }
}
