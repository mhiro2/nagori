use nagori_core::{EntryId, Result, Sensitivity, SourceApp};
use rusqlite::{OptionalExtension, params};

use super::SqliteStore;
use super::convert::{parse_sensitivity_strict, storage_err};

impl SqliteStore {
    /// The source app and sensitivity of a live entry, read from the entry
    /// row alone. For callers that only need to know where an entry came
    /// from (the palette's source-app icon), so they do not pay for the body
    /// and search document that [`get`](nagori_core::EntryRepository::get)
    /// loads. `None` for a missing or deleted entry; the inner source is
    /// `None` when the capture recorded no app.
    pub async fn get_entry_source(
        &self,
        id: EntryId,
    ) -> Result<Option<(Option<SourceApp>, Sensitivity)>> {
        self.run_blocking(move |store| {
            let conn = store.conn()?;
            conn.query_row(
                "SELECT source_app_name, source_bundle_id, source_executable_path, sensitivity
                 FROM entries
                 WHERE id = ?1 AND deleted_at IS NULL",
                params![id.to_string()],
                |row| {
                    let name: Option<String> = row.get(0)?;
                    let bundle_id: Option<String> = row.get(1)?;
                    let executable_path: Option<String> = row.get(2)?;
                    let sensitivity = parse_sensitivity_strict(&row.get::<_, String>(3)?)?;
                    let source =
                        (name.is_some() || bundle_id.is_some() || executable_path.is_some())
                            .then_some(SourceApp {
                                bundle_id,
                                name,
                                executable_path,
                            });
                    Ok((source, sensitivity))
                },
            )
            .optional()
            .map_err(storage_err)
        })
        .await
    }
}
