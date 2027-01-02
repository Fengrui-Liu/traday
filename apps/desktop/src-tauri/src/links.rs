//! Universal immutable provenance & cross-entity reference graph (`entity_links`).
//!
//! Hard invariants:
//! - Every edge pins exact `(kind, id, rev)` endpoints and cannot be silently mutated in place.
//! - Self-links are rejected.
//! - `supersedes` edges must form an acyclic DAG (checked via BFS before insert).
use crate::{store::Store, tools::i18n_err};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashSet, VecDeque};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, Hash, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    JournalEntry,
    JournalDay,
    Method,
    PortfolioPlan,
    News,
    Filing,
    Event,
}

impl EntityKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::JournalEntry => "journal_entry",
            Self::JournalDay => "journal_day",
            Self::Method => "method",
            Self::PortfolioPlan => "portfolio_plan",
            Self::News => "news",
            Self::Filing => "filing",
            Self::Event => "event",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "journal_entry" => Ok(Self::JournalEntry),
            "journal_day" => Ok(Self::JournalDay),
            "method" => Ok(Self::Method),
            "portfolio_plan" => Ok(Self::PortfolioPlan),
            "news" => Ok(Self::News),
            "filing" => Ok(Self::Filing),
            "event" => Ok(Self::Event),
            _ => Err("error.linkInvalidKind".into()),
        }
    }
}

#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, Hash, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum LinkRelation {
    AppliesMethod,
    IgnoresMethod,
    Supports,
    Refutes,
    CitesEvidence,
    TransmitsEvent,
    Supersedes,
    BacksAllocation,
}

impl LinkRelation {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AppliesMethod => "applies_method",
            Self::IgnoresMethod => "ignores_method",
            Self::Supports => "supports",
            Self::Refutes => "refutes",
            Self::CitesEvidence => "cites_evidence",
            Self::TransmitsEvent => "transmits_event",
            Self::Supersedes => "supersedes",
            Self::BacksAllocation => "backs_allocation",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "applies_method" => Ok(Self::AppliesMethod),
            "ignores_method" => Ok(Self::IgnoresMethod),
            "supports" => Ok(Self::Supports),
            "refutes" => Ok(Self::Refutes),
            "cites_evidence" => Ok(Self::CitesEvidence),
            "transmits_event" => Ok(Self::TransmitsEvent),
            "supersedes" => Ok(Self::Supersedes),
            "backs_allocation" => Ok(Self::BacksAllocation),
            _ => Err("error.linkInvalidRelation".into()),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct EntityLink {
    pub id: String,
    pub from_kind: EntityKind,
    pub from_id: String,
    pub from_rev: i64,
    pub to_kind: EntityKind,
    pub to_id: String,
    pub to_rev: i64,
    pub relation: LinkRelation,
    pub note: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateEntityLinkInput {
    pub from_kind: EntityKind,
    #[schemars(length(min = 1, max = 128))]
    pub from_id: String,
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub from_rev: i64,
    pub to_kind: EntityKind,
    #[schemars(length(min = 1, max = 128))]
    pub to_id: String,
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub to_rev: i64,
    pub relation: LinkRelation,
    #[serde(default)]
    #[schemars(length(max = 500))]
    pub note: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct EntityLinkQuery {
    #[serde(default)]
    pub kind: Option<EntityKind>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub relation: Option<LinkRelation>,
    #[serde(default)]
    pub limit: Option<usize>,
}

fn db(_: rusqlite::Error) -> String {
    "error.linkDb".into()
}

fn check_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 128 || trimmed.contains('\0') {
        return Err("error.linkInvalidEndpoint".into());
    }
    Ok(trimmed.to_owned())
}

fn row_to_link(r: &rusqlite::Row<'_>) -> rusqlite::Result<EntityLink> {
    let fk_raw: String = r.get(1)?;
    let tk_raw: String = r.get(4)?;
    let rel_raw: String = r.get(7)?;
    let from_kind = EntityKind::parse(&fk_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, e.into())
    })?;
    let to_kind = EntityKind::parse(&tk_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, e.into())
    })?;
    let relation = LinkRelation::parse(&rel_raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, e.into())
    })?;
    Ok(EntityLink {
        id: r.get(0)?,
        from_kind,
        from_id: r.get(2)?,
        from_rev: r.get(3)?,
        to_kind,
        to_id: r.get(5)?,
        to_rev: r.get(6)?,
        relation,
        note: r.get(8)?,
        created_at: r.get(9)?,
    })
}

/// Checks whether adding `from -> to` under `supersedes` would create a cycle.
fn would_create_supersedes_cycle(
    conn: &Connection,
    from_kind: &str,
    from_id: &str,
    to_kind: &str,
    to_id: &str,
) -> Result<bool> {
    let mut visited: HashSet<(String, String)> = HashSet::new();
    let mut queue: VecDeque<(String, String)> = VecDeque::new();
    queue.push_back((to_kind.to_owned(), to_id.to_owned()));
    let mut stmt = conn
        .prepare(
            "SELECT to_kind, to_id FROM entity_links
             WHERE relation='supersedes' AND from_kind=?1 AND from_id=?2",
        )
        .map_err(db)?;
    while let Some((cur_kind, cur_id)) = queue.pop_front() {
        if cur_kind == from_kind && cur_id == from_id {
            return Ok(true);
        }
        if !visited.insert((cur_kind.clone(), cur_id.clone())) {
            continue;
        }
        let nexts: Vec<(String, String)> = stmt
            .query_map(params![cur_kind, cur_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db)?
            .collect::<rusqlite::Result<_>>()
            .map_err(db)?;
        for next in nexts {
            queue.push_back(next);
        }
    }
    Ok(false)
}

pub(crate) fn has_links_for_conn(conn: &Connection, kind: EntityKind, id: &str) -> Result<bool> {
    let kind_str = kind.as_str();
    conn.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM entity_links
           WHERE (from_kind=?1 AND from_id=?2) OR (to_kind=?1 AND to_id=?2)
         )",
        params![kind_str, id],
        |r| r.get(0),
    )
    .map_err(db)
}

pub(crate) fn list_journal_links_with_conn(conn: &Connection) -> Result<Vec<EntityLink>> {
    let mut stmt = conn
        .prepare(
            "SELECT id, from_kind, from_id, from_rev, to_kind, to_id, to_rev, relation, note, created_at
             FROM entity_links
             WHERE from_kind IN ('journal_entry','journal_day')
                OR to_kind IN ('journal_entry','journal_day')
             ORDER BY created_at DESC, rowid DESC",
        )
        .map_err(db)?;
    let rows = stmt.query_map([], row_to_link).map_err(db)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db)
}

impl Store {
    pub fn list_entity_links(&self, query: &EntityLinkQuery) -> Result<Vec<EntityLink>> {
        self.list_entity_links_filtered(query, true, true)
    }

    pub(crate) fn list_entity_links_filtered(
        &self,
        query: &EntityLinkQuery,
        allow_portfolio: bool,
        allow_sec: bool,
    ) -> Result<Vec<EntityLink>> {
        let conn = self.conn()?;
        let kind_str = query.kind.map(EntityKind::as_str);
        let id_str = query
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let rel_str = query.relation.map(LinkRelation::as_str);
        let limit = query.limit.unwrap_or(200).clamp(1, 500) as i64;
        let allow_portfolio_flag: i64 = if allow_portfolio { 1 } else { 0 };
        let allow_sec_flag: i64 = if allow_sec { 1 } else { 0 };
        let mut stmt = conn
            .prepare(
                "SELECT id, from_kind, from_id, from_rev, to_kind, to_id, to_rev, relation, note, created_at
                 FROM entity_links
                 WHERE (?1 IS NULL OR (from_kind=?1 AND (?2 IS NULL OR from_id=?2))
                                   OR (to_kind=?1 AND (?2 IS NULL OR to_id=?2)))
                   AND (?2 IS NULL OR from_id=?2 OR to_id=?2)
                   AND (?3 IS NULL OR relation=?3)
                   AND (?4 = 1 OR (from_kind != 'portfolio_plan' AND to_kind != 'portfolio_plan' AND relation != 'backs_allocation'))
                   AND (?5 = 1 OR (from_kind != 'filing' AND to_kind != 'filing'))
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?6",
            )
            .map_err(db)?;
        let rows = stmt
            .query_map(
                params![
                    kind_str,
                    id_str,
                    rel_str,
                    allow_portfolio_flag,
                    allow_sec_flag,
                    limit
                ],
                row_to_link,
            )
            .map_err(db)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db)
    }

    pub fn create_entity_link(&self, input: CreateEntityLinkInput) -> Result<EntityLink> {
        let from_id = check_id(&input.from_id)?;
        let to_id = check_id(&input.to_id)?;
        if input.from_rev < 0 || input.to_rev < 0 {
            return Err("error.linkInvalidRevision".into());
        }
        if input.from_kind == input.to_kind && from_id == to_id && input.from_rev == input.to_rev {
            return Err("error.linkSelfReference".into());
        }
        let note = input.note.trim().to_owned();
        if note.chars().count() > 500 || note.contains('\0') {
            return Err(i18n_err("error.linkNoteTooLong", json!({"limit": 500})));
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(db)?;
        if input.relation == LinkRelation::Supersedes {
            if input.from_kind == input.to_kind && from_id == to_id {
                return Err("error.linkSupersedesCycle".into());
            }
            if would_create_supersedes_cycle(
                &tx,
                input.from_kind.as_str(),
                &from_id,
                input.to_kind.as_str(),
                &to_id,
            )? {
                return Err("error.linkSupersedesCycle".into());
            }
        }
        // Idempotent upsert-ignore: return existing identical link if already pinned.
        let existing = tx
            .query_row(
                "SELECT id, from_kind, from_id, from_rev, to_kind, to_id, to_rev, relation, note, created_at
                 FROM entity_links
                 WHERE from_kind=?1 AND from_id=?2 AND from_rev=?3
                   AND to_kind=?4 AND to_id=?5 AND to_rev=?6 AND relation=?7",
                params![
                    input.from_kind.as_str(),
                    &from_id,
                    input.from_rev,
                    input.to_kind.as_str(),
                    &to_id,
                    input.to_rev,
                    input.relation.as_str(),
                ],
                row_to_link,
            );
        if let Ok(found) = existing {
            return Ok(found);
        }

        let link = EntityLink {
            id: Uuid::new_v4().to_string(),
            from_kind: input.from_kind,
            from_id,
            from_rev: input.from_rev,
            to_kind: input.to_kind,
            to_id,
            to_rev: input.to_rev,
            relation: input.relation,
            note,
            created_at: Utc::now().to_rfc3339(),
        };
        tx.execute(
            "INSERT INTO entity_links(id,from_kind,from_id,from_rev,to_kind,to_id,to_rev,relation,note,created_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                &link.id,
                link.from_kind.as_str(),
                &link.from_id,
                link.from_rev,
                link.to_kind.as_str(),
                &link.to_id,
                link.to_rev,
                link.relation.as_str(),
                &link.note,
                &link.created_at,
            ],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(link)
    }

    pub fn delete_entity_link(&self, id: &str) -> Result<bool> {
        Uuid::parse_str(id).map_err(|_| "error.linkInvalidId")?;
        let conn = self.conn()?;
        let edge: Option<(String, String)> = conn
            .query_row(
                "SELECT from_kind, relation FROM entity_links WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db)?;
        if let Some((from_kind, relation)) = edge {
            if from_kind == EntityKind::PortfolioPlan.as_str()
                && relation == LinkRelation::BacksAllocation.as_str()
            {
                return Err("error.linkImmutablePlanEdge".into());
            }
        }
        let changed = conn
            .execute("DELETE FROM entity_links WHERE id=?1", [id])
            .map_err(db)?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use std::path::Path;

    #[test]
    fn enforces_immutability_self_link_rejection_and_supersedes_dag() {
        let db = store::open(Path::new(":memory:")).unwrap();

        // Self-link rejected
        assert!(db
            .create_entity_link(CreateEntityLinkInput {
                from_kind: EntityKind::JournalEntry,
                from_id: "e1".into(),
                from_rev: 1,
                to_kind: EntityKind::JournalEntry,
                to_id: "e1".into(),
                to_rev: 1,
                relation: LinkRelation::Supports,
                note: String::new(),
            })
            .is_err());

        // Method link creation & reverse lookup
        let link = db
            .create_entity_link(CreateEntityLinkInput {
                from_kind: EntityKind::JournalEntry,
                from_id: "e1".into(),
                from_rev: 1,
                to_kind: EntityKind::Method,
                to_id: "m1".into(),
                to_rev: 2,
                relation: LinkRelation::AppliesMethod,
                note: "Checked cash conversion".into(),
            })
            .unwrap();

        // Duplicate identical link is idempotent
        let dup = db
            .create_entity_link(CreateEntityLinkInput {
                from_kind: EntityKind::JournalEntry,
                from_id: "e1".into(),
                from_rev: 1,
                to_kind: EntityKind::Method,
                to_id: "m1".into(),
                to_rev: 2,
                relation: LinkRelation::AppliesMethod,
                note: "Different note ignored".into(),
            })
            .unwrap();
        assert_eq!(dup.id, link.id);

        // Reverse lookup from method finds the link
        let rev = db
            .list_entity_links(&EntityLinkQuery {
                kind: Some(EntityKind::Method),
                id: Some("m1".into()),
                relation: None,
                limit: None,
            })
            .unwrap();
        assert_eq!(rev.len(), 1);
        assert_eq!(rev[0].from_id, "e1");

        // SQLite trigger blocks in-place mutation of entity_links
        let conn = db.conn().unwrap();
        assert!(conn
            .execute(
                "UPDATE entity_links SET note='tampered' WHERE id=?1",
                [&link.id]
            )
            .is_err());
        drop(conn);

        // Supersedes DAG: e2 -> e1, e3 -> e2 allowed; e1 -> e3 creates cycle -> rejected
        db.create_entity_link(CreateEntityLinkInput {
            from_kind: EntityKind::JournalEntry,
            from_id: "e2".into(),
            from_rev: 1,
            to_kind: EntityKind::JournalEntry,
            to_id: "e1".into(),
            to_rev: 1,
            relation: LinkRelation::Supersedes,
            note: String::new(),
        })
        .unwrap();
        db.create_entity_link(CreateEntityLinkInput {
            from_kind: EntityKind::JournalEntry,
            from_id: "e3".into(),
            from_rev: 1,
            to_kind: EntityKind::JournalEntry,
            to_id: "e2".into(),
            to_rev: 1,
            relation: LinkRelation::Supersedes,
            note: String::new(),
        })
        .unwrap();
        assert!(db
            .create_entity_link(CreateEntityLinkInput {
                from_kind: EntityKind::JournalEntry,
                from_id: "e1".into(),
                from_rev: 1,
                to_kind: EntityKind::JournalEntry,
                to_id: "e3".into(),
                to_rev: 1,
                relation: LinkRelation::Supersedes,
                note: String::new(),
            })
            .is_err());

        assert!(db.delete_entity_link(&link.id).unwrap());
    }
}
