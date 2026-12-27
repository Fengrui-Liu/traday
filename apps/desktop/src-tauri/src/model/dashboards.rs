//! Local adaptation of thesysdev/opendashboards lib/agent/index.ts (MIT).
//! A turn reads an in-memory snapshot. Writes are *proposals* carried back to
//! the preview, never DB calls. The same turn builds the OpenUI program.
use super::Result;
use serde_json::{json, Value};

const LIST: &str = "list_dashboards";
const READ: &str = "read_dashboard";
const CREATE: &str = "create_dashboard";
const EDIT: &str = "edit_dashboard";
const DELETE: &str = "delete_dashboard";

// OpenDashboards' system prompt and compiled z.toJSONSchema definitions.
// Only the persistence, provider call and confirmation are local.
fn upstream() -> &'static Value {
    static AGENT: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        serde_json::from_str(include_str!("opendashboards.json"))
            .expect("OpenDashboards agent manifest")
    })
}
pub fn instructions() -> &'static str {
    upstream()["system"].as_str().unwrap()
}
pub fn definitions() -> Vec<Value> {
    upstream()["tools"].as_array().unwrap().clone()
}

pub fn manages(name: &str) -> bool {
    matches!(name, LIST | READ | CREATE | EDIT | DELETE)
}

fn find<'a>(items: &'a Value, id: &Value) -> Result<&'a Value> {
    items
        .as_array()
        .and_then(|items| items.iter().find(|x| x["id"].is_string() && x["id"] == *id))
        .ok_or_else(|| "找不到对应看板，请重新读取".into())
}

#[derive(Default)]
pub struct Builder {
    pub plan: Option<Value>,
    read: std::collections::HashSet<String>,
}
impl Builder {
    pub fn call(&mut self, workspace: &Value, name: &str, args: &Value) -> Result<Value> {
        let boards = workspace["boards"].as_array().ok_or("工作区不可用")?;
        let def = definitions()
            .into_iter()
            .find(|d| d["name"] == name)
            .ok_or("未知操作")?;
        let params = &def["parameters"];
        let obj = args.as_object().ok_or("请提供看板参数")?;
        if params["required"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|k| !obj.contains_key(k.as_str().unwrap()))
            || obj.iter().any(|(k, v)| {
                let p = &params["properties"][k];
                p.is_null()
                    || v.as_str().is_none_or(|s| {
                        s.trim().is_empty()
                            || s.chars().count() > p["maxLength"].as_u64().unwrap_or(200) as usize
                    })
            })
        {
            return Err("看板操作参数无效".into());
        }
        let summary = |b: &Value| json!({"dashboard":b["id"],"title":b["title"],"description":b["description"]});
        if name == LIST {
            return Ok(Value::Array(boards.iter().map(summary).collect()));
        }
        let intent = match name {
            CREATE => {
                json!({"op":"create","title":args["title"],"description":args["description"]})
            }
            _ => {
                let b = find(&workspace["boards"], &args["dashboard"])?;
                let id = b["id"].as_str().unwrap();
                match name {
                    READ => {
                        let mut result = summary(b);
                        let program = b["program"]["openUI"].as_str().ok_or("看板定义无效")?;
                        result["program"] = json!(program);
                        if let Some(scripts) = b["program"].get("scripts") {
                            result["scripts"] = scripts.clone();
                        }
                        result["autoArrange"] = json!(b["autoArrange"].as_bool().unwrap_or(true));
                        if result.to_string().len() > super::agent_tools::MAX_RESULT_BYTES {
                            return Err("整张看板超出本轮可读取范围，请先缩小看板".into());
                        }
                        self.read.insert(id.to_owned());
                        return Ok(result);
                    }
                    DELETE if boards.len() <= 1 => return Err("至少保留一张看板".into()),
                    DELETE => json!({"op":"delete","dashboard":id,"title":b["title"]}),
                    EDIT if self.read.contains(id) => {
                        json!({"op":"edit","dashboard":id})
                    }
                    _ => return Err("请先 read_dashboard 核对目标看板".into()),
                }
            }
        };
        if self
            .plan
            .as_ref()
            .is_some_and(|existing| existing != &intent)
        {
            return Err("每轮只能预览一次看板操作".into());
        }
        self.plan = Some(intent.clone());
        Ok(json!({"pending":intent,"saved":false,"next":match name{
            DELETE=>"返回 answer 告知用户等待确认。",
            CREATE=>"用本轮真实数据工具查询，再用 preview 输出完整 Dashboard，看板标题和说明单独显示。",
            EDIT=>"用 dashboard 库对刚读到的完整 program 输出 patch。autoArrange 为 true 时卡片自动向上填补空位。修改布局时只改目标 Panel 的坐标或宽高。删除卡片时从所属 Section 移除对应 Panel 引用，删除空 Section，保留其他布局、查询和筛选。",
            _=>unreachable!()
        }}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_are_scoped_to_the_read_snapshot_and_never_persisted() {
        let body = "root = Dashboard([])";
        let ws = json!({"boards":[{"id":"a","title":"title","program":{"openUI":body}}]});
        let mut b = Builder::default();
        let args = json!({"dashboard":"a","prompt":"edit"});
        assert!(b.call(&ws, EDIT, &args).is_err());
        assert!(b.call(&ws, DELETE, &json!({"dashboard":"a"})).is_err());
        assert_eq!(b.call(&ws, LIST, &json!({})).unwrap()[0]["dashboard"], "a");
        let dashboard = b.call(&ws, READ, &json!({"dashboard":"a"})).unwrap();
        assert_eq!(dashboard["program"], body);
        assert_eq!(dashboard["autoArrange"], true);
        let mut free = ws.clone();
        free["boards"][0]["autoArrange"] = json!(false);
        assert_eq!(
            Builder::default()
                .call(&free, READ, &json!({"dashboard":"a"}))
                .unwrap()["autoArrange"],
            false
        );
        assert!(b
            .call(
                &ws,
                EDIT,
                &json!({"dashboard":"a","prompt":"edit","block":"x"})
            )
            .is_err());
        assert_eq!(b.call(&ws, EDIT, &args).unwrap()["saved"], false);
        assert_eq!(b.plan, Some(json!({"op":"edit","dashboard":"a"})));
        assert!(b
            .call(
                &ws,
                CREATE,
                &json!({"title":"new","description":"overview","prompt":"make"})
            )
            .is_err());
        assert_eq!(ws["boards"][0]["program"]["openUI"], body);
    }
}
