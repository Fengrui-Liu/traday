//! Dynamic tables. Models can only describe fields already observed in an
//! authorized response. All SQL identifiers and types are controlled here.
use super::*;
use rusqlite::{
    params_from_iter,
    types::{Value as Sql, ValueRef},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum Kind {
    Integer,
    Real,
    Text,
    Boolean,
    Any,
}
impl Kind {
    fn sql(self) -> &'static str {
        match self {
            Self::Integer | Self::Boolean => "INTEGER",
            Self::Real => "REAL",
            Self::Text => "TEXT",
            Self::Any => "ANY",
        }
    }
    fn of(v: &Value) -> Self {
        if v.is_i64() {
            Self::Integer
        } else if v.is_number() {
            Self::Real
        } else if v.is_boolean() {
            Self::Boolean
        } else if v.is_string() {
            Self::Text
        } else {
            Self::Any
        }
    }
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Kind,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Plan {
    pub columns: Vec<Field>,
    pub primary_key: Vec<String>,
    pub indexes: Vec<String>,
    pub time_column: String,
    pub history: bool,
}
pub fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
fn list(names: &[String]) -> String {
    names.iter().map(|n| ident(n)).collect::<Vec<_>>().join(",")
}
pub fn bind(value: &Value) -> Result<Sql> {
    Ok(match value {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(*b as i64),
        Value::String(s) => Sql::Text(s.clone()),
        Value::Number(n) if n.is_i64() => Sql::Integer(n.as_i64().unwrap()),
        Value::Number(n) if n.is_f64() => Sql::Real(n.as_f64().ok_or("无效数值")?),
        _ => return Err("只接受文本、布尔、64 位整数、实数和空值".into()),
    })
}
pub fn decode(v: ValueRef<'_>) -> Result<Value> {
    match v {
        ValueRef::Null => Ok(Value::Null),
        ValueRef::Integer(n) => Ok(json!(n)),
        ValueRef::Real(n) if n.is_finite() => Ok(json!(n)),
        ValueRef::Text(s) => Ok(json!(std::str::from_utf8(s).map_err(|_| "无效列内容")?)),
        _ => Err("查询结果包含不可展示的数值或二进制内容".into()),
    }
}
fn iso_time(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.parse::<chrono::NaiveDate>().is_ok() || chrono::DateTime::parse_from_rfc3339(s).is_ok()
    })
}

impl Plan {
    pub fn infer(rows: &[Value]) -> Self {
        let columns = rows[0]
            .as_object()
            .unwrap()
            .keys()
            .map(|name| {
                let kind = rows
                    .iter()
                    .filter(|r| !r[name].is_null())
                    .map(|r| Kind::of(&r[name]))
                    .reduce(|a, b| {
                        if a == b {
                            a
                        } else if matches!(
                            (a, b),
                            (Kind::Integer, Kind::Real) | (Kind::Real, Kind::Integer)
                        ) {
                            Kind::Real
                        } else {
                            Kind::Any
                        }
                    })
                    .unwrap_or(Kind::Any);
                Field {
                    name: name.clone(),
                    kind,
                }
            })
            .collect();
        Self {
            columns,
            primary_key: vec![],
            indexes: vec![],
            time_column: String::new(),
            history: false,
        }
    }
    pub fn profile(&self, rows: &[Value]) -> Value {
        let fields = self.columns.iter().map(|f| {
            let name = &f.name;
            let values = rows.iter().map(|v| &v[name]).filter(|v| !v.is_null()).collect::<Vec<_>>();
            let distinct = values.iter().map(|v| v.to_string()).collect::<BTreeSet<_>>().len();
            let dates = !values.is_empty() && values.iter().all(|v| iso_time(v));
            json!({"name":name,"type":f.kind,"distinct":distinct,"nonNull":values.len(),"isoDate":dates})
        }).collect::<Vec<_>>();
        json!({"rows":rows.len(),"fields":fields})
    }
    pub fn validate(&self, rows: &[Value]) -> Result<()> {
        let mut names = BTreeSet::new();
        let observed = rows.first().and_then(Value::as_object).ok_or("缺少字段")?;
        if self.columns.len() != observed.len()
            || self.columns.is_empty()
            || self.columns.len() > 32
            || self.indexes.len() > 4
            || self.primary_key.len() > 8
        {
            return Err("列、主键或索引数量无效".into());
        }
        for f in &self.columns {
            let n = f.name.to_ascii_lowercase();
            if !observed.contains_key(&f.name)
                || n == "_position"
                || n.contains('\0')
                || !names.insert(n)
            {
                return Err("表结构包含未知、保留或重复的列".into());
            }
        }
        for keys in [&self.indexes, &self.primary_key] {
            if keys.iter().collect::<BTreeSet<_>>().len() != keys.len()
                || keys.iter().any(|k| !observed.contains_key(k))
            {
                return Err("键或索引使用了未知或重复字段".into());
            }
        }
        if !self.time_column.is_empty() && !observed.contains_key(&self.time_column)
            || self.history && !self.primary_key.contains(&self.time_column)
        {
            return Err("历史表需要包含时间列的稳定主键".into());
        }
        for r in rows {
            if r.as_object()
                .is_none_or(|obj| obj.keys().ne(observed.keys()))
            {
                return Err("每条记录必须包含同一组字段".into());
            }
            if !self.time_column.is_empty() {
                let time = &r[&self.time_column];
                if !time.is_null() && !iso_time(time) {
                    return Err("时间列应为 ISO 日期或带时区的时间戳".into());
                }
            }
            for f in &self.columns {
                let value = &r[&f.name];
                if value.is_null() {
                    if self.primary_key.contains(&f.name) {
                        return Err("主键不能为空".into());
                    }
                    continue;
                }
                let kind = Kind::of(value);
                if f.kind != Kind::Any
                    && kind != f.kind
                    && !(kind == Kind::Integer && f.kind == Kind::Real)
                {
                    return Err(format!("字段 {} 类型变化，已保留原数据", f.name));
                }
            }
        }
        Ok(())
    }
    fn create(&self, c: &Connection, id: &str, temporary: bool) -> rusqlite::Result<()> {
        let mut columns = self
            .columns
            .iter()
            .map(|f| format!("{} {}", ident(&f.name), f.kind.sql()))
            .collect::<Vec<_>>();
        columns.push("_position INTEGER NOT NULL".into());
        let keys = if self.primary_key.is_empty() {
            "_position".into()
        } else {
            list(&self.primary_key)
        };
        columns.push(format!("PRIMARY KEY ({keys})"));
        c.execute(
            &format!(
                "CREATE {} TABLE {} ({}) STRICT",
                if temporary { "TEMP" } else { "" },
                ident(id),
                columns.join(",")
            ),
            [],
        )?;
        if !temporary {
            for (i, name) in self.indexes.iter().enumerate() {
                c.execute(
                    &format!(
                        "CREATE INDEX {} ON {} ({})",
                        ident(&format!("idx_{id}_{i}")),
                        ident(id),
                        ident(name)
                    ),
                    [],
                )?;
            }
        }
        Ok(())
    }
    // A typed staging table validates the whole batch (including composite
    // uniqueness). Only changed records are written to disk.
    fn merge(&self, c: &Connection, id: &str, rows: &[Value]) -> rusqlite::Result<()> {
        self.create(c, "_incoming", true)?;
        let names = self
            .columns
            .iter()
            .map(|c| c.name.clone())
            .chain(["_position".to_owned()])
            .collect::<Vec<_>>();
        let markers = vec!["?"; names.len()].join(",");
        let mut put = c.prepare(&format!("INSERT INTO temp._incoming VALUES ({markers})"))?;
        for (i, row) in rows.iter().enumerate() {
            let mut vals = self
                .columns
                .iter()
                .map(|f| bind(&row[&f.name]).map_err(|_| rusqlite::Error::InvalidQuery))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            vals.push(Sql::Integer(i as i64));
            put.execute(params_from_iter(vals))?;
        }
        drop(put);
        let table = ident(id);
        let fields = list(&names);
        let updates = names
            .iter()
            .map(|n| format!("excluded.{}", ident(n)))
            .collect::<Vec<_>>()
            .join(",");
        c.execute(
            &format!(
                "INSERT INTO {table} ({fields}) SELECT {fields} FROM temp._incoming WHERE true
            ON CONFLICT DO UPDATE SET ({fields})=({updates}) WHERE ({fields}) IS NOT ({updates})"
            ),
            [],
        )?;
        if !self.history {
            let same_key = if self.primary_key.is_empty() {
                "src._position = dst._position".into()
            } else {
                self.primary_key
                    .iter()
                    .map(|key| {
                        let name = ident(key);
                        format!("src.{name} = dst.{name}")
                    })
                    .collect::<Vec<_>>()
                    .join(" AND ")
            };
            c.execute(
                &format!(
                    "DELETE FROM {table} AS dst WHERE NOT EXISTS
                    (SELECT 1 FROM temp._incoming AS src WHERE {same_key})"
                ),
                [],
            )?;
        }
        c.execute("DROP TABLE temp._incoming", [])?;
        Ok(())
    }
}

fn check_id(id: &str) -> Result<()> {
    if id
        .strip_prefix("json_")
        .is_none_or(|v| v.len() != 32 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("数据集标识无效".into());
    }
    Ok(())
}

impl Warehouse {
    pub fn plan(&self, id: &str) -> Result<Option<Plan>> {
        check_id(id)?;
        let text: Option<String> = self.with(|c| {
            c.query_row("SELECT definition FROM _datasets WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()
        })?;
        text.map(|s| serde_json::from_str(&s).map_err(|_| "无法读取表结构".into()))
            .transpose()
    }
    pub fn import(&self, id: &str, schema: &Plan, rows: &[Value], stamp: &Stamp) -> Result<()> {
        self.commit_batch(id, schema, rows, stamp, true)
    }
    pub fn refresh(&self, id: &str, schema: &Plan, rows: &[Value], stamp: &Stamp) -> Result<()> {
        self.commit_batch(id, schema, rows, stamp, false)
    }
    fn commit_batch(
        &self,
        id: &str,
        schema: &Plan,
        rows: &[Value],
        stamp: &Stamp,
        create: bool,
    ) -> Result<()> {
        check_id(id)?;
        schema.validate(rows)?;
        let definition = json!(schema).to_string();
        self.with(|c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let current: Option<String> = tx
                .query_row(
                    "SELECT definition FROM _datasets WHERE id=?1",
                    [id],
                    |row| row.get(0),
                )
                .optional()?;
            match current {
                None if create => {
                    tx.execute(
                        "INSERT INTO _datasets VALUES(?1,?2,1)",
                        params![id, definition],
                    )?;
                    schema.create(&tx, id, false)?;
                }
                Some(old) if old == definition => {}
                // A refresh that finishes after removal must never recreate the table.
                _ => return Ok(Err("连接已移除或表结构已变化，请重新查询".into())),
            }
            if let Err(error) = schema.merge(&tx, id, rows) {
                if error.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
                    return Ok(Err("主键冲突，整批数据未写入，请检查所选主键".into()));
                }
                return Err(error);
            }
            stamp.save(&tx, id)?;
            tx.commit()?;
            Ok(Ok(()))
        })?
    }
    pub fn renew(&self, id: &str, next_check: i64) -> Result<()> {
        // Conditional 304 responses leave data and the original observation time intact.
        self.with(|c| {
            c.execute(
                "UPDATE _sync SET next_check=?2 WHERE resource=?1",
                params![id, next_check],
            )
        })?;
        Ok(())
    }
    pub fn remove(&self, id: &str) -> Result<()> {
        check_id(id)?;
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(&format!("DROP TABLE IF EXISTS {}", ident(id)), [])?;
            tx.execute("DELETE FROM _datasets WHERE id=?1", [id])?;
            tx.execute("DELETE FROM _sync WHERE resource=?1", [id])?;
            tx.commit()
        })
    }
    pub fn page(&self, id: &str, plan: &Plan, limit: usize, offset: usize) -> Result<Value> {
        check_id(id)?;
        let table = ident(id);
        let stamp = self.stamp(id)?;
        let order = if plan.history {
            format!("{} DESC, _position", ident(&plan.time_column))
        } else {
            "_position".into()
        };
        let fields = list(
            &plan
                .columns
                .iter()
                .map(|f| f.name.clone())
                .collect::<Vec<_>>(),
        );
        self.with(|db| {
            let total: i64 = db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
            let total = total as usize;
            if offset >= total {
                return Ok(Err("offset 已超出返回的数据范围".to_string()))
            }
            let mut stmt = db.prepare(&format!(
                "SELECT {fields} FROM {table} ORDER BY {order} LIMIT ?1 OFFSET ?2"
            ))?;
            let mut query = stmt.query(params![limit as i64, offset as i64])?;
            let mut rows = vec![];
            while let Some(r) = query.next()? {
                let mut row = json!({});
                for (i,field) in plan.columns.iter().enumerate() {
                    row[&field.name] = if field.kind == Kind::Boolean {
                        json!(r.get::<_,Option<bool>>(i)?)
                    } else {
                        decode(r.get_ref(i)?).map_err(|_|rusqlite::Error::InvalidQuery)?
                    };
                }
                rows.push(row);
            }
            Ok(Ok(json!({"rows":rows,"total":total,"truncated":offset+rows.len()<total,"asOf":stamp.observed})))
        })?
    }
}
