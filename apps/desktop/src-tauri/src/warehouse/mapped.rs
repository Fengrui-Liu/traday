//! Compile-time static row mapping for batched warehouse tables.

/// Builds a strict `INSERT` (empty `keys`) or `ON CONFLICT(...) DO UPDATE SET`
/// statement from compile-time static table and column identifiers.
pub(crate) fn write_statement(
    table: &'static str,
    columns: &[&'static str],
    keys: &[&'static str],
) -> String {
    debug_assert!(keys.iter().all(|k| columns.contains(k)));
    let col_list = columns.join(", ");
    let placeholders = vec!["?"; columns.len()].join(", ");
    if keys.is_empty() {
        return format!("INSERT INTO {table} ({col_list}) VALUES ({placeholders})");
    }
    let updates = columns
        .iter()
        .copied()
        .filter(|name| !keys.contains(name))
        .map(|name| format!("{name}=excluded.{name}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "INSERT INTO {table} ({col_list}) VALUES ({placeholders}) ON CONFLICT({}) DO UPDATE SET {updates}",
        keys.join(", ")
    )
}

/// Declares a batched table's public fields once (tail `batch_id` private, `observed_at` public)
/// and derives its public column list, full projection, positional decoder, and cached writer.
macro_rules! mapped_row {
    (@read $row:ident, $pos:expr) => {
        $row.get($pos)?
    };
    (@read $row:ident, $pos:expr, $ty:ident) => {
        $ty::from_db(&$row.get::<_, String>($pos)?)?
    };
    (@bind $value:expr) => {
        $value
    };
    (@bind $value:expr, $ty:ident) => {
        $value.as_str()
    };
    (
        $kind:ident,
        $table:literal,
        $public:ident,
        $cols:ident,
        $vis:vis $read:ident,
        $save:ident,
        [$($key:ident),* $(,)?],
        { $($name:ident $(: $converter:ident)?),+ $(,)? }
    ) => {
        pub(crate) const $public: &[&str] = &[$(stringify!($name),)+ "observed_at"];
        const $cols: &str = concat!($(stringify!($name), ", ",)+ "batch_id, observed_at");

        $vis fn $read(r: &rusqlite::Row<'_>) -> rusqlite::Result<$kind> {
            let mut idx = 0usize;
            let mut next = || {
                let pos = idx;
                idx += 1;
                pos
            };
            Ok($kind {
                $(
                    $name: $crate::warehouse::mapped::mapped_row!(
                        @read r, next() $(, $converter)?
                    ),
                )+
                batch_id: r.get(next())?,
                observed_at: r.get(next())?,
            })
        }

        $vis fn $save(
            c: &rusqlite::Connection,
            item: &$kind,
        ) -> rusqlite::Result<()> {
            static SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
                $crate::warehouse::mapped::write_statement(
                    $table,
                    &[$(stringify!($name),)+ "batch_id", "observed_at"],
                    &[$(stringify!($key)),*],
                )
            });
            c.execute(
                &SQL,
                rusqlite::params![
                    $(
                        $crate::warehouse::mapped::mapped_row!(
                            @bind item.$name $(, $converter)?
                        ),
                    )+
                    item.batch_id,
                    item.observed_at,
                ],
            )?;
            Ok(())
        }
    };
}

pub(crate) use mapped_row;
