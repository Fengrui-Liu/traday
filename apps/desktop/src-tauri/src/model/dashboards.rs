//! Local adaptation of thesysdev/opendashboards lib/agent/index.ts (MIT).
//! A turn reads an in-memory snapshot. Writes are *proposals* carried back to
//! the preview, never DB calls. The same turn builds the OpenUI program.
use super::Result;
use crate::tools::ToolSpec;
use serde::Deserialize;
use serde_json::{json, Value};

const LIST: &str = "list_dashboards";
const READ: &str = "read_dashboard";
const CREATE: &str = "create_dashboard";
const EDIT: &str = "edit_dashboard";
const DELETE: &str = "delete_dashboard";

#[derive(Deserialize)]
struct UpstreamManifest {
    system: String,
    tools: Vec<ToolSpec>,
}

// OpenDashboards' system prompt and compiled z.toJSONSchema definitions.
// Only the persistence, provider call and confirmation are local.
fn upstream() -> &'static UpstreamManifest {
    static AGENT: std::sync::OnceLock<UpstreamManifest> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        serde_json::from_str(include_str!("opendashboards.json"))
            .expect("OpenDashboards agent manifest")
    })
}
pub fn instructions() -> &'static str {
    &upstream().system
}
pub fn definitions() -> Vec<ToolSpec> {
    upstream().tools.clone()
}

pub fn manages(name: &str) -> bool {
    matches!(name, LIST | READ | CREATE | EDIT | DELETE)
}

fn find<'a>(items: &'a Value, id: &Value) -> Result<&'a Value> {
    items
        .as_array()
        .and_then(|items| items.iter().find(|x| x["id"].is_string() && x["id"] == *id))
        .ok_or_else(|| "Dashboard not found; list dashboards again".into())
}

#[derive(Default)]
pub struct Builder {
    pub plan: Option<Value>,
    read: std::collections::HashSet<String>,
}
impl Builder {
    pub fn call(&mut self, workspace: &Value, name: &str, args: &Value) -> Result<Value> {
        let boards = workspace["boards"]
            .as_array()
            .ok_or("Workspace unavailable")?;
        let def = upstream()
            .tools
            .iter()
            .find(|d| d.name == name)
            .ok_or("Unknown dashboard action")?;
        crate::tools::validate_schema(&def.parameters, args)?;
        if args.as_object().is_none_or(|o| {
            o.values()
                .any(|v| v.as_str().is_some_and(|s| s.trim().is_empty()))
        }) {
            return Err("Invalid dashboard action arguments".into());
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
                        let program = b["program"]["openUI"]
                            .as_str()
                            .ok_or("Invalid dashboard definition")?;
                        result["program"] = json!(program);
                        if let Some(scripts) = b["program"].get("scripts") {
                            result["scripts"] = scripts.clone();
                        }
                        result["autoArrange"] = json!(b["autoArrange"].as_bool().unwrap_or(true));
                        if result.to_string().len() > super::agent_tools::MAX_RESULT_BYTES {
                            return Err(
                                "Dashboard exceeds turn read limit; reduce board size".into()
                            );
                        }
                        self.read.insert(id.to_owned());
                        return Ok(result);
                    }
                    DELETE if boards.len() <= 1 => {
                        return Err("At least one dashboard must remain".into())
                    }
                    DELETE => json!({"op":"delete","dashboard":id,"title":b["title"]}),
                    EDIT if self.read.contains(id) => {
                        json!({"op":"edit","dashboard":id})
                    }
                    _ => {
                        return Err("Call `read_dashboard` first to verify the target board".into())
                    }
                }
            }
        };
        if self
            .plan
            .as_ref()
            .is_some_and(|existing| existing != &intent)
        {
            return Err("Only one dashboard preview action is allowed per turn".into());
        }
        self.plan = Some(intent.clone());
        Ok(json!({"pending":intent,"saved":false,"next":match name{
            DELETE=>"Reply with a brief answer asking the user to confirm deletion.",
            CREATE=>"Query real data with this turn's tools, then submit a complete Dashboard via preview (title and description render separately).",
            EDIT=>"Submit a dashboard patch against the program just read. When autoArrange is true, cards compact upward automatically. For layout edits, update only the target Panel coordinates/size; for deletions, remove the Panel reference from its Section and drop empty Sections while preserving other layout, queries, and filters.",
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
